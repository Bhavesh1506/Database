mod common;
use stratadb::{
    Column, DataType, Database, Schema,
    sql::{SqlError, bind, parse},
};
#[test]
fn syntax() {
    for s in [
        "sELect 'it''s;雪', -9223372036854775808, (1+2)*3 /* ; */;",
        "SELECT \"weird name\" FROM t -- ;",
        "create unique index a on t(x)",
        "insert into t(x) values(1),(2)",
        "update t set x=x-1 where x is not null",
    ] {
        parse(s).unwrap();
    }
    for s in [
        "",
        "select (1",
        "select 1; select 2",
        "select 'x",
        "select /*",
        "select 1.2",
        "delete t",
        "select 1 where",
        "select 1 from t group",
        "select 1 +",
        "select 9223372036854775808",
        "select * from (select 1)",
        "select 1 = 2 = 3",
    ] {
        assert!(matches!(parse(s), Err(SqlError::Syntax { .. })), "{s}");
    }
    for s in [
        format!("select {}1", "(".repeat(10000)),
        format!("select 1{}", "+1".repeat(20000)),
        "a".repeat(1100000),
    ] {
        assert!(parse(&s).is_err());
    }
}
#[test]
fn binding() {
    let t = common::Temp::new();
    let mut db = Database::create(&t.0, 1).unwrap();
    db.create_table(
        "t",
        Schema::new(vec![
            Column::new("x", DataType::Integer, false),
            Column::new("s", DataType::Text, true),
        ])
        .unwrap(),
    )
    .unwrap();
    for s in [
        "select x from missing",
        "select z from t",
        "select x from t a join t b on a.x=b.x",
        "select s+1 from t",
        "select x from t where x",
        "select s,count(*) from t",
        "select x from t group by s",
        "select sum(s) from t",
        "select sum(count(*)) from t",
        "select x from t where count(x)>0",
        "insert into t(x,x) values(1,2)",
        "insert into t(s) values('x')",
        "update t set x=false",
        "insert into t values(NULL,'a')",
        "select count(*) from t group by count(*)",
    ] {
        assert!(
            matches!(bind(&db, parse(s).unwrap()), Err(SqlError::Bind(_))),
            "{s}"
        );
    }
    for s in [
        "select a.x,b.s from t a inner join t as b on a.x=b.x",
        "select s,count(*) as n from t group by s having count(*)>0 order by n desc",
        "insert into t(x) values(1)",
    ] {
        bind(&db, parse(s).unwrap()).unwrap();
    }
}
