/// Minimal reproducer for RocksDB SIGTRAP crash
///
/// Required conditions to trigger the crash:
/// 1. Custom merge operator
/// 2. Multiple WriteBatches (at least 2)
/// 3. At least one merge operation per batch
/// 4. WAL disabled (write_options.disable_wal = true)
///
/// Crashes during DB cleanup/drop with exit code 133 (SIGTRAP)
use rocksdb::{MergeOperands, Options, WriteBatch, WriteOptions, DB};

fn merge_concat(_key: &[u8], existing: Option<&[u8]>, operands: &MergeOperands) -> Option<Vec<u8>> {
    let mut result = existing.map(|v| v.to_vec()).unwrap_or_default();
    for op in operands.iter() {
        result.extend_from_slice(op);
    }
    Some(result)
}

fn main() {
    println!("Minimal RocksDB SIGTRAP reproducer");

    let temp_dir = tempfile::tempdir().unwrap();
    let mut options = Options::default();
    options.create_if_missing(true);
    // options.set_merge_operator_associative("merge", merge_concat);

    let db = DB::open(&options, temp_dir.path()).unwrap();

    let mut write_options = WriteOptions::default();
    write_options.disable_wal(true);

    println!("WriteBatch 1...");
    let mut batch1 = WriteBatch::new();
    batch1.merge(b"key", b"a");
    db.write_opt(batch1, &write_options).unwrap();

    // println!("WriteBatch 2...");
    // let mut batch2 = WriteBatch::new();
    // batch2.merge(b"key", b"b");
    // db.write_opt(batch2, &write_options).unwrap();
    //
    // println!("Verify result...");
    // if let Some(val) = db.get(b"key").unwrap() {
    //     assert_eq!(&val[..], b"ab");
    //     println!("Result: {:?}", std::str::from_utf8(&val).unwrap());
    // }

    println!("Cleanup...");
    // SIGTRAP happens here during drop
}
