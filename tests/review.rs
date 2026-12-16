mod common;
use stratadb::{Column, DataType, DiskManager, PAGE_SIZE, Schema, Value, sql};

#[test]
fn bounded_decoder_and_frontend_mutations() {
    let schema = Schema::new(vec![Column::new("x", DataType::Text, false)]).unwrap();
    let bytes = schema.encode(&[Value::String("日本語".into())]).unwrap();
    for i in 0..bytes.len() {
        assert!(schema.decode(&bytes[..i]).is_err());
    }
    for mut seed in [7943u64, 104729, 881726] {
        for n in 1..=512 {
            let data: Vec<_> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    (seed >> 56) as u8
                })
                .collect();
            if let Ok(row) = schema.decode(&data) {
                assert_eq!(schema.encode(&row).unwrap(), data);
            }
            let query = format!("SELECT (1 + {})", String::from_utf8_lossy(&data));
            let _ = sql::statements(&query);
            let _ = sql::parse(&query);
        }
    }
}

#[test]
fn detect_single_bit_page_damage() {
    let tmp = common::Temp::new();
    let mut disk = DiskManager::create(&tmp.0).unwrap();
    let mut page = disk.allocate().unwrap();
    page.insert(b"record").unwrap();
    disk.write(&page).unwrap();
    drop(disk);
    let mut bytes = std::fs::read(&tmp.0).unwrap();
    for pos in (PAGE_SIZE..bytes.len()).step_by(127) {
        bytes[pos] ^= 1;
        std::fs::write(&tmp.0, &bytes).unwrap();
        assert!(
            DiskManager::open(&tmp.0)
                .and_then(|mut d| d.read(page.id()))
                .is_err()
        );
        bytes[pos] ^= 1;
    }
}
