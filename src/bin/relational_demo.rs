use stratadb::{Column, DataType::*, Database, Error, Result, Schema, Value::*};

fn main() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "strata-tables-{}-{}.strata",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    println!("Creating {}", path.display());
    let mut db = Database::create(&path, 1)?;
    let users = db.create_table(
        "users",
        Schema::new(vec![
            Column::new("id", Integer, false),
            Column::new("name", Text, true),
            Column::new("active", Boolean, false),
        ])?,
    )?;
    let notes = db.create_table(
        "notes",
        Schema::new(vec![Column::new("body", Text, false)])?,
    )?;
    let ada = [Int(7), String("Ada".into()), Bool(true)];
    let id = db.insert(users, &ada)?;
    db.insert(users, &[Int(8), Null, Bool(false)])?;
    for i in 0..250 {
        db.insert(notes, &[String(format!("note {i} {}", "🦀".repeat(20)))])?;
    }
    db.close()?;
    let db = Database::open(&path, 1)?;
    for table in db.tables() {
        let count = db
            .scan(table.id)?
            .try_fold(0, |n, result| result.map(|_| n + 1))?;
        println!("{} ({:?}): {count} rows", table.name, table.id);
        let expected = if table.id == users { 2 } else { 250 };
        if count != expected {
            return Err(Error::Corrupt("demo row count"));
        }
    }
    let found = db
        .get(users, id)?
        .ok_or(Error::Corrupt("demo row missing"))?;
    if found != ada {
        return Err(Error::Corrupt("demo row mismatch"));
    }
    println!(
        "{} data pages, one frame. {id:?} -> {found:?}",
        db.page_count()
    );
    db.close()
}
