mod common;
use common::Temp;
use stratadb::{
    Database, Row,
    Value::*,
    sql::{Session, SqlError, SqlResult},
};
fn rows(db: &mut Database, sql: &str) -> Vec<Row> {
    db.execute_sql(sql).unwrap().rows
}

#[test]
fn quoted_names_scripts_and_errors() -> SqlResult<()> {
    let (_t, mut db) = setup();
    let sql = r#"-- ; empty
 CREATE TABLE "Case" ("x""y" TEXT);
 INSERT INTO "Case" VALUES ('雪;it''s'),('/*;*/'); /* ; */
 SELECT "x""y" FROM "Case" ORDER BY "x""y";"#;
    let parts = stratadb::sql::statements(sql)?;
    assert_eq!(parts.len(), 3);
    for part in &parts[..2] {
        db.execute_sql(part)?;
    }
    assert_eq!(
        rows(&mut db, parts[2]),
        [vec![String("/*;*/".into())], vec![String("雪;it's".into())]]
    );
    assert!(db.execute_sql("select * from Case").is_err());
    assert!(db.execute_sql("select sum(id) from t where 1").is_err());
    assert!(db.execute_sql("select sum(id) from t having id=1").is_err());
    assert_eq!(
        rows(&mut db, "select sum(id),avg(id),avg(NULL) from t"),
        [vec![Int(10), String("5/2".into()), Null]]
    );
    assert!(db.execute_sql("update t set id=1/(id-3)").is_err());
    assert_eq!(rows(&mut db, "select sum(id) from t"), [vec![Int(10)]]);
    Ok(())
}

#[test]
fn sql_indexed_key_change_visits_each_target_once() -> SqlResult<()> {
    let (_t, mut db) = setup();
    db.execute_sql("create index key_idx on t(id)")?;
    assert_eq!(
        db.execute_sql("update t set id=id+1 where id<=4")?.affected,
        Some(4)
    );
    assert_eq!(
        rows(&mut db, "select id from t where id>0 order by id"),
        [vec![Int(2)], vec![Int(3)], vec![Int(4)], vec![Int(5)]]
    );
    db.verify_index(db.index_named("key_idx").unwrap().id)?;
    Ok(())
}
fn setup() -> (Temp, Database) {
    let t = Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    rows(
        &mut db,
        "create table t(id integer not null, s text, b boolean)",
    );
    rows(
        &mut db,
        "insert into t values(3,'a',true),(2,'z',false),(1,'a',null),(4,null,true)",
    );
    (t, db)
}
#[test]
fn math_logic() {
    let (_t, mut db) = setup();
    assert_eq!(
        rows(
            &mut db,
            "select 1+2*3,(1+2)*3, not null, null=null, null is null, null and false, null or true, true and null, false or null, not 1=2"
        ),
        [vec![
            Int(7),
            Int(9),
            Null,
            Null,
            Bool(true),
            Bool(false),
            Bool(true),
            Null,
            Null,
            Bool(true)
        ]]
    );
    for s in [
        "select 1/0",
        "select 9223372036854775807+1",
        "select -9223372036854775808/-1",
        "select 1%0",
    ] {
        assert!(matches!(db.execute_sql(s), Err(SqlError::Execution(_))));
    }
    assert_eq!(
        rows(
            &mut db,
            "select id from t where not b or b is null order by id desc"
        ),
        [vec![Int(2)], vec![Int(1)]]
    );
}
#[test]
fn join_group_sort() {
    let (_t, mut db) = setup();
    rows(&mut db, "create table labels(key text, v integer)");
    assert_eq!(
        rows(
            &mut db,
            "select count(*),count(v),sum(v),min(v),max(v),avg(v) from labels"
        ),
        [vec![Int(0), Int(0), Null, Null, Null, Null]]
    );
    rows(
        &mut db,
        "insert into labels(v,key) values (2,'a'), (3,'a'), (7,'z'),(99,null)",
    );
    assert_eq!(
        rows(
            &mut db,
            "select x.s, count(*) as n,sum(l.v),avg(l.v) from t x inner join labels l on x.s=l.key group by x.s having count(*)>1 order by n desc"
        ),
        [vec![
            String("a".into()),
            Int(4),
            Int(10),
            String("5/2".into())
        ]]
    );
    assert_eq!(
        rows(
            &mut db,
            "select s,count(b),min(id),max(id) from t group by s order by s"
        ),
        [
            vec![Null, Int(1), Int(4), Int(4)],
            vec![String("a".into()), Int(1), Int(1), Int(3)],
            vec![String("z".into()), Int(1), Int(2), Int(2)]
        ]
    );
    assert_eq!(
        rows(
            &mut db,
            "select id as k from t order by k desc limit 2 offset 1"
        ),
        [vec![Int(3)], vec![Int(2)]]
    );
}
#[test]
fn updates_and_reopen() -> SqlResult<()> {
    let (t, mut db) = setup();
    rows(&mut db, "create unique index u on t(id)");
    rows(&mut db, "create index ss on t(s)");
    let table = db.table_named("t").unwrap().id;
    let id = db.scan(table)?.next().unwrap()?.0;
    assert_eq!(
        db.execute_sql("update t set id=id+10, b=not b where id>=2")?
            .affected,
        Some(3)
    );
    assert!(db.execute_sql("update t set id=1 where id=13").is_err());
    assert_eq!(
        db.execute_sql("delete from t where id=13")?.affected,
        Some(1)
    );
    assert!(db.execute_sql("insert into t(id) values(20),(20)").is_err());
    assert!(db.get(table, id)?.is_none());
    db.close()?;
    let mut db = Database::open(&t.0, 1)?;
    for ix in db.list_indexes() {
        db.verify_index(ix.id)?;
    }
    assert_eq!(
        rows(&mut db, "select id from t order by id"),
        [vec![Int(1)], vec![Int(12)], vec![Int(14)], vec![Int(20)]]
    );
    rows(&mut db, "drop index ss");
    assert!(db.index_named("ss").is_none());
    Ok(())
}
#[test]
fn indexed_and_forced_heap() {
    let (_t, mut db) = setup();
    let mut seed = 7943u32;
    for i in 0..600 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let s = if i % 7 == 0 {
            "NULL".into()
        } else {
            format!("'v{}'", seed % 9)
        };
        rows(
            &mut db,
            &format!("insert into t values({}, {s},true)", i - 300),
        );
    }
    rows(&mut db, "create index ix on t(id)");
    rows(&mut db, "create index ss on t(s)");
    assert!(
        format!("{:?}", rows(&mut db, "explain select * from t where id=1"))
            .contains("IndexLookup")
    );
    assert!(
        format!(
            "{:?}",
            rows(&mut db, "explain select * from t where id>=3 and id<20")
        )
        .contains("IndexRange")
    );
    let generated = (0..32).map(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let low = i64::from(seed % 700) - 350;
        let high = low + i64::from((seed >> 16) % 150);
        let left = if seed & 1 == 0 { ">" } else { ">=" };
        let right = if seed & 2 == 0 { "<" } else { "<=" };
        format!("id {left} {low} and id {right} {high} and (s is null or b)")
    });
    for p in [
        "id=1",
        "id>=-10 and id<50 and b",
        "s is null",
        "s='v3'",
        "id>900",
        "s>'v2' and s<='v8'",
        "id<8 or id=9",
        "id>=20 and id<1",
        "id=null",
        "s is not null",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain(generated)
    {
        let q = format!("select id,s,b from t where {p} order by id,s,b");
        let a = rows(&mut db, &q);
        let b = Session::new(&mut db)
            .force_heap(true)
            .execute(&q)
            .unwrap()
            .rows;
        assert_eq!(a, b, "{q}");
    }
}
