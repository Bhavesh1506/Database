use super::*;
#[test]
fn retention_is_bounded_and_released() {
    let t = crate::common::Temp::new();
    let db = SharedDatabase::create(&t.0, 1).unwrap();
    let mut clients: Vec<_> = (0..12).map(|_| db.session().unwrap()).collect();
    for s in &mut clients {
        s.execute("select 1").unwrap();
    }
    assert_eq!(db.0.idle.load(Ordering::Relaxed), 8);
    drop(clients);
    assert_eq!(db.0.idle.load(Ordering::Relaxed), 0);
}
use std::{
    cell::RefCell,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
const LIMIT: Duration = Duration::from_secs(15);
type Probe = (Sender<()>, Receiver<()>);
thread_local! {static PROBE:RefCell<Option<Probe>>=const{RefCell::new(None)};}
pub(crate) fn read_probe() {
    if let Some((entered, release)) = PROBE.take() {
        entered.send(()).unwrap();
        release.recv_timeout(LIMIT).unwrap();
    }
}
#[test]
fn simultaneous_index_page_reads() {
    let temp = crate::common::Temp::new();
    let db = SharedDatabase::create(&temp.0, 1).unwrap();
    let mut setup = db.session().unwrap();
    for q in [
        "create table a(k int)",
        "insert into a values(7)",
        "create index ix on a(k)",
    ] {
        setup.execute(q).unwrap();
    }
    let (tx, rx) = mpsc::channel();
    let mut jobs = Vec::new();
    for _ in 0..2 {
        let db = db.clone();
        let tx = tx.clone();
        let (go, wait) = mpsc::channel();
        jobs.push((
            go,
            thread::spawn(move || {
                let mut reader = db.session().unwrap();
                reader.begin_read_only().unwrap();
                PROBE.set(Some((tx, wait)));
                assert_eq!(
                    reader.execute("select k from a where k=7").unwrap().rows,
                    [vec![crate::Value::Int(7)]]
                );
                reader.commit().unwrap();
            }),
        ));
    }
    // Both queries must be inside DiskManager::read before either can finish.
    for _ in 0..2 {
        rx.recv_timeout(LIMIT).unwrap();
    }
    assert_eq!(db.locks().unwrap().readers, 2);
    for (go, _) in &jobs {
        go.send(()).unwrap();
    }
    for (_, job) in jobs {
        job.join().unwrap();
    }
}
