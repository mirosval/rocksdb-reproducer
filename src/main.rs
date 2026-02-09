/// Minimal reproducer for RocksDB SIGTRAP crash

use rocksdb::{DB, MergeOperands, Options, WriteBatch, WriteOptions};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, bitcode::Encode, bitcode::Decode)]
enum SimpleHLL {
    Empty,
    Single(u64),
    Few(HashSet<u64>),
}

impl SimpleHLL {
    fn new_hashed(value: u64) -> Self {
        SimpleHLL::Single(value)
    }

    fn merge(&mut self, other: SimpleHLL) {
        *self = match std::mem::replace(self, SimpleHLL::Empty) {
            SimpleHLL::Empty => other,
            SimpleHLL::Single(s) => match other {
                SimpleHLL::Empty => SimpleHLL::Single(s),
                SimpleHLL::Single(so) if s == so => SimpleHLL::Single(so),
                SimpleHLL::Single(so) => {
                    let mut set = HashSet::new();
                    set.insert(s);
                    set.insert(so);
                    SimpleHLL::Few(set)
                }
                SimpleHLL::Few(mut fo) => {
                    fo.insert(s);
                    SimpleHLL::Few(fo)
                }
            },
            SimpleHLL::Few(mut f) => match other {
                SimpleHLL::Empty => SimpleHLL::Few(f),
                SimpleHLL::Single(so) => {
                    f.insert(so);
                    SimpleHLL::Few(f)
                }
                SimpleHLL::Few(fo) => {
                    f.extend(fo);
                    SimpleHLL::Few(f)
                }
            },
        };
    }

    fn cardinality(&self) -> usize {
        match self {
            SimpleHLL::Empty => 0,
            SimpleHLL::Single(_) => 1,
            SimpleHLL::Few(s) => s.len(),
        }
    }
}

fn hll_merge(_key: &[u8], existing_val: Option<&[u8]>, operands: &MergeOperands) -> Option<Vec<u8>> {
    let mut hll = match existing_val {
        Some(val) => bitcode::decode::<SimpleHLL>(val).ok()?,
        None => SimpleHLL::Empty,
    };

    for op in operands.iter() {
        let other_hll = bitcode::decode::<SimpleHLL>(op).ok()?;
        hll.merge(other_hll);
    }

    Some(bitcode::encode(&hll))
}

fn hash(v: u64) -> u64 {
    v.wrapping_mul(0x9e3779b97f4a7c15)
}

fn main() {
    println!("Running minimal RocksDB crash reproducer...");

    let temp_dir = tempfile::tempdir().unwrap();
    let mut options = Options::default();
    options.create_if_missing(true);
    options.set_merge_operator_associative("hll_merge", hll_merge);
    options.increase_parallelism(1);
    options.set_max_write_buffer_number(2);
    options.set_write_buffer_size(64 * 1024 * 1024);

    let db = DB::open(&options, temp_dir.path()).unwrap();

    let key = bitcode::encode(&0u8);
    let mut write_options = WriteOptions::default();
    write_options.disable_wal(true);

    println!("Performing WriteBatch merge operations...");
    for batch_num in 0..5 {
        let mut batch = WriteBatch::new();
        for i in 0..20 {
            let val = batch_num * 20 + i;
            batch.merge(&key, bitcode::encode(&SimpleHLL::new_hashed(hash(val))));
        }
        db.write_opt(batch, &write_options).unwrap();
        println!("  Batch {} completed", batch_num + 1);
    }

    println!("Verifying result...");
    if let Some(val) = db.get(&key).unwrap() {
        let hll: SimpleHLL = bitcode::decode(&val).unwrap();
        let cardinality = hll.cardinality();
        println!("  Cardinality: {} (expected: 100)", cardinality);
        assert_eq!(cardinality, 100);
    }

    println!("Test completed, cleaning up...");
    // Crash happens here during drop
}
