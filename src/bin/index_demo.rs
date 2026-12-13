use std::ops::Bound::{Excluded, Included};
use stratadb::{
    Column, DataType, Database, Error, Result, Schema,
    Value::{Int, String},
};

fn main() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "strata-index-{}-{}.strata",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    println!("Creating {}", path.display());
    let mut db = Database::create(&path, 1)?;
    let table = db.create_table(
        "parts",
        Schema::new(vec![
            Column::new("batch", DataType::Integer, false),
            Column::new("label", DataType::Text, false),
        ])?,
    )?;
    for i in 0..2000 {
        db.insert(table, &[Int(i % 500), String(format!("part {i}"))])?;
    }
    let ix = db.create_index(table, "by_batch", "batch", false)?;
    println!("After build: {:?}", db.validate_index(ix)?);
    let matches = db.index_lookup(ix, &Int(42))?.collect::<Result<Vec<_>>>()?;
    println!("Batch 42: {matches:?}");
    let [first, second, _, _] = matches.as_slice() else {
        return Err(Error::Corrupt("expected four matches"));
    };
    for entry in db.index_range_scan(ix, Included(&Int(41)), Excluded(&Int(44)))? {
        println!("[41, 44) {:?}", entry?.1);
    }
    if !db.update(table, first.0, &[Int(999), String("moved".into())])?
        || !db.delete(table, second.0)?
    {
        return Err(Error::Corrupt("demo maintenance"));
    }
    db.close()?;
    let db = Database::open(&path, 1)?;
    db.verify_index(ix)?;
    let before = db.stats();
    let indexed = db.index_lookup(ix, &Int(42))?.collect::<Result<Vec<_>>>()?;
    let middle = db.stats();
    let mut heap = Vec::new();
    for item in db.scan(table)? {
        let entry = item?;
        if entry.1[0] == Int(42) {
            heap.push(entry);
        }
    }
    let after = db.stats();
    if indexed != heap || indexed.len() != 2 {
        return Err(Error::Corrupt("demo index/heap mismatch"));
    }
    println!(
        "After reopen: {} matches, {} indexed logical reads vs {} heap scan reads",
        indexed.len(),
        middle.reads - before.reads,
        after.reads - middle.reads
    );
    if std::env::args_os().any(|arg| arg == "--tree") {
        db.describe_index(ix, &mut std::io::stdout())?;
    }
    db.close()
}
