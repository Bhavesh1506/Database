use std::{
    env, fs,
    io::{self, BufRead, IsTerminal, Write},
    path::PathBuf,
};
use stratadb::{
    Database, Value,
    sql::{Output, complete, statements},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn cell(v: &Value, batch: bool) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(true) => "TRUE".into(),
        Value::Bool(false) => "FALSE".into(),
        Value::Int(n) => n.to_string(),
        Value::String(s) if batch => format!("{s:?}"),
        Value::String(s) => s
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t"),
    }
}
fn display(out: Output, batch: bool) {
    if let Some(n) = out.affected {
        if batch {
            println!("@{n}");
        } else {
            println!("{n} rows affected");
        }
        return;
    }
    if batch {
        for row in out.rows {
            println!(
                "{}",
                row.iter()
                    .map(|v| cell(v, true))
                    .collect::<Vec<_>>()
                    .join("\t")
            );
        }
        println!("@end");
        return;
    }
    let mut widths: Vec<_> = out.columns.iter().map(|s| s.chars().count()).collect();
    for row in &out.rows {
        for (width, v) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell(v, false).chars().count());
        }
    }
    let print = |fields: Vec<String>| {
        println!(
            "{}",
            fields
                .iter()
                .zip(&widths)
                .map(|(s, w)| format!("{s:w$}"))
                .collect::<Vec<_>>()
                .join(" | ")
        )
    };
    print(out.columns);
    println!(
        "{}",
        widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("-+-")
    );
    for row in &out.rows {
        print(row.iter().map(|v| cell(v, false)).collect());
    }
    println!("{} rows", out.rows.len());
}

fn meta(db: &Database, cmd: &str) -> Result<bool> {
    match cmd {
        ".exit" => return Ok(false),
        ".help" => {
            println!(
                "End SQL with ;   .tables   .schema   .indexes   .stats   .sync   .exit\nBEGIN / COMMIT / ROLLBACK. Exit rolls back active work."
            )
        }
        ".tables" => {
            for t in db.tables() {
                println!("{}", t.name);
            }
        }
        ".schema" => {
            for t in db.tables() {
                let cols = t
                    .schema
                    .columns()
                    .iter()
                    .map(|c| {
                        format!(
                            "\"{}\" {:?}{}",
                            c.name.replace('"', "\"\""),
                            c.data_type,
                            if c.nullable { "" } else { " NOT NULL" }
                        )
                    })
                    .collect::<Vec<_>>();
                println!(
                    "CREATE TABLE \"{}\" ({});",
                    t.name.replace('"', "\"\""),
                    cols.join(", ")
                );
            }
        }
        ".indexes" => {
            for ix in db.list_indexes() {
                let t = db.table(ix.table)?;
                println!(
                    "{}{} on {}({}) root {}",
                    if ix.unique { "UNIQUE " } else { "" },
                    ix.name,
                    t.name,
                    t.schema.columns()[ix.column_index()].name,
                    ix.root.0
                );
            }
        }
        ".stats" => println!(
            "{} pages, {:?}, {:?}",
            db.page_count(),
            db.stats(),
            db.transaction_state()
        ),
        ".sync" => {
            db.sync()?;
            println!(
                "Synchronized committed storage. {:?}",
                db.transaction_state()
            );
        }
        _ => return Err(format!("unknown command {cmd}").into()),
    }
    Ok(true)
}
fn shell(db: &mut Database, input: impl BufRead, interactive: bool, batch: bool) -> Result<()> {
    let mut pending = String::new();
    let mut lines = input.lines();
    loop {
        if interactive {
            print!(
                "{}",
                if pending.is_empty() {
                    "stratadb> "
                } else {
                    "      ... "
                }
            );
            io::stdout().flush()?;
        }
        let line = lines.next().transpose()?;
        let eof = line.is_none();
        if let Some(line) = line {
            if pending.is_empty() && line.trim_start().starts_with('.') {
                match meta(db, line.trim()) {
                    Ok(false) => break,
                    Ok(true) => continue,
                    Err(e) if interactive => {
                        eprintln!("{e}");
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            pending.push_str(&line);
            pending.push('\n');
            if matches!(complete(&pending), Ok(false)) {
                continue;
            }
        }
        let mut run = || -> Result<()> {
            for sql in statements(&pending)? {
                display(db.execute_sql(sql)?, batch);
            }
            Ok(())
        };
        if let Err(e) = run() {
            if !interactive {
                return Err(e);
            }
            eprintln!("{e}");
        }
        pending.clear();
        if eof {
            break;
        }
    }
    Ok(())
}
fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let path = PathBuf::from(
        args.next()
            .ok_or("usage: stratadb DATABASE [SCRIPT] [--batch]")?,
    );
    let mut batch = false;
    let mut script = None;
    for arg in args {
        if arg == "--batch" {
            batch = true;
        } else if script.replace(PathBuf::from(arg)).is_some() {
            return Err("too many arguments".into());
        }
    }
    let file = script.map(fs::File::open).transpose()?;
    let mut db = if path.try_exists()? {
        Database::open(path, 32)?
    } else {
        Database::create(path, 32)?
    };
    let result = if let Some(f) = file {
        shell(&mut db, io::BufReader::new(f), false, batch)
    } else {
        shell(
            &mut db,
            io::stdin().lock(),
            io::stdin().is_terminal() && !batch,
            batch,
        )
    };
    finish(db, result)
}
fn finish(db: Database, result: Result<()>) -> Result<()> {
    match (result, db.close()) {
        (Err(primary), Err(close)) => {
            Err(format!("{primary} (close also failed with {close})").into())
        }
        (Err(primary), Ok(())) => Err(primary),
        (Ok(()), closed) => closed.map_err(Into::into),
    }
}
#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod common;
#[test]
fn close_preserves_commit_diagnostic() {
    let tmp = common::Temp::new();
    let mut db = Database::create(&tmp.0, 1).unwrap();
    let wal = tmp.0.with_added_extension("wal");
    fs::write(&wal, b"occupied").unwrap();
    let result = shell(&mut db, &b"create table a(k int);\n"[..], false, true);
    let error = finish(db, result).unwrap_err().to_string();
    fs::remove_file(wal).unwrap();
    drop(tmp);
    assert!(error.contains("aborted before publication"), "{error}");
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
