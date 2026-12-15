//! A fresh database, two readers, a queued writer and serialized transfers.
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use stratadb::{
    Error, SharedDatabase,
    Value::Int,
    sql::{SqlError, SqlResult},
};
const WAIT: Duration = Duration::from_secs(15);
const READ: &str = "SELECT balance FROM accounts WHERE id=1";
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: concurrency_demo NEW_DATABASE")?;
    let db = SharedDatabase::create(path, 1)?;
    let mut setup = db.session()?;
    for q in [
        "begin",
        "create table accounts(id integer,balance integer)",
        "insert into accounts values(1,50),(2,50)",
        "create unique index ix on accounts(id)",
        "commit",
    ] {
        setup.execute(q)?;
    }
    let (ready, rx) = mpsc::channel();
    let mut readers = Vec::new();
    for _ in 0..2 {
        let owner = db.clone();
        let ready = ready.clone();
        let (release, go) = mpsc::channel();
        readers.push((
            release,
            thread::spawn(move || -> SqlResult<()> {
                let mut s = owner.session()?;
                s.begin_read_only()?;
                let original = s.execute(READ)?.rows;
                ready.send((s.id(), original.clone())).unwrap();
                go.recv_timeout(WAIT).unwrap();
                assert_eq!(s.execute(READ)?.rows, original);
                s.commit()?;
                Ok(())
            }),
        ));
    }
    for _ in 0..2 {
        let (id, row) = rx.recv_timeout(WAIT)?;
        println!("Reader {id} holds a read lease and sees {row:?}");
    }
    let owner = db.clone();
    let writer = thread::spawn(move || -> SqlResult<()> {
        let mut s = owner.session()?;
        s.set_timeout(WAIT);
        s.begin()?;
        s.execute("update accounts set balance=balance-10 where id=1")?;
        s.execute("update accounts set balance=balance+10 where id=2")?;
        s.commit()?;
        Ok(())
    });
    let until = Instant::now() + WAIT;
    while db.locks()?.waiting_writers != 1 {
        if Instant::now() > until {
            return Err("writer failed to queue".into());
        }
        thread::yield_now();
    }
    println!("Writer queued behind {} readers", db.locks()?.readers);
    setup.set_timeout(Duration::ZERO);
    assert!(matches!(
        setup.execute(READ),
        Err(SqlError::Storage(Error::LockTimeout))
    ));
    println!("Late reader timed out without overtaking the writer");
    for (release, job) in readers {
        release.send(())?;
        job.join().expect("reader panicked")?;
    }
    writer.join().expect("writer panicked")?;
    setup.set_timeout(WAIT);
    assert_eq!(setup.execute(READ)?.rows, [vec![Int(40)]]);
    println!("Fresh reader sees committed balance 40");
    let mut transfers = Vec::new();
    for sign in [1, -1, 1, -1] {
        let owner = db.clone();
        transfers.push(thread::spawn(move || -> SqlResult<()> {
            let mut s = owner.session()?;
            for _ in 0..5 {
                s.begin()?;
                s.execute(&format!(
                    "update accounts set balance=balance+({sign}) where id=1"
                ))?;
                s.execute(&format!(
                    "update accounts set balance=balance-({sign}) where id=2"
                ))?;
                s.commit()?;
            }
            Ok(())
        }));
    }
    for job in transfers {
        job.join().expect("transfer panicked")?;
    }
    let rows = setup
        .execute("select balance from accounts order by id")?
        .rows;
    assert_eq!(rows, [vec![Int(40)], vec![Int(60)]]);
    assert_eq!(
        setup.execute("select sum(balance) from accounts")?.rows,
        [vec![Int(100)]]
    );
    println!("20 competing transfers completed. Balances 40 and 60, total 100.");
    setup.close()?;
    Ok(())
}
