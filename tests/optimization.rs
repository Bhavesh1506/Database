mod common;
#[test]
fn bounded_sort_matches_full_sort() -> SqlResult<()> {
    let tmp = common::Temp::new();
    let mut db = Database::create(&tmp.0, 1)?;
    db.execute_sql("create table a(id int,v int)")?;
    let values = (0..513)
        .map(|i| {
            format!(
                "({i},{})",
                if i % 7 == 0 {
                    "null".into()
                } else {
                    (i % 11).to_string()
                }
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    db.execute_sql(&format!("insert into a values{values}"))?;
    for order in ["v desc", "v,id desc", "v desc,id", "id%5,id"] {
        for (limit, offset) in [(0, 3), (1, 0), (9, 21), (10, 510), (500, 600)] {
            let q = format!("select id,v from a order by {order} limit {limit} offset {offset}");
            assert_eq!(
                db.execute_sql(&q)?.rows,
                Session::new(&mut db)
                    .force_full_sort(true)
                    .execute(&q)?
                    .rows
            );
        }
    }
    assert!(
        db.execute_sql("select 1/(512-id) from a order by id limit 1")
            .is_err()
    );
    Ok(())
}
use stratadb::{
    Database,
    sql::{Session, SqlResult},
};
#[test]
fn equality_join_matches_nested_and_keeps_duplicate_order() -> SqlResult<()> {
    let tmp = common::Temp::new();
    let mut db = Database::create(&tmp.0, 1)?;
    for q in [
        "create table a(k text,x int)",
        "create table b(k text,y int)",
        "insert into a values ('雪',1),(null,2),('雪',3),('a',4)",
        "insert into b values ('雪',8),('a',3),('雪',2),(null,9)",
    ] {
        db.execute_sql(q)?;
    }
    for q in [
        "select x,y from a join b on b.k=a.k",
        "select x,y from a join b on a.k=b.k and x<y",
        "select a.x,b.y,c.y from a join b on a.k=b.k join b c on b.k=c.k and b.y<>c.y",
        "select a.x,count(*) from a join b on a.k=b.k group by a.x order by a.x",
    ] {
        let plan = format!("{:?}", db.execute_sql(&format!("explain {q}"))?.rows);
        assert!(plan.contains("HashJoin"));
        let result = db.execute_sql(q)?.rows;
        assert_eq!(
            result,
            Session::new(&mut db).force_nested(true).execute(q)?.rows
        );
    }
    for p in ["a.x<b.y", "a.k=b.k or x=y", "a.k=b.k and 1/(x-1)=0"] {
        let plan = db.execute_sql(&format!("explain select * from a join b on {p}"))?;
        assert!(format!("{:?}", plan.rows).contains("NestedLoop"));
    }
    assert!(
        db.execute_sql("select * from a join b on a.k=b.k and 1/(x-2)=0")
            .is_err()
    );
    Ok(())
}
