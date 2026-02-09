# RocksDB Miscompilation Reproducer

This project reproduces a SIGTRAP crash in RocksDB when using merge operators with bitcode serialization.

## Problem Description

- **Symptom**: Program crashes with exit code 133 (SIGTRAP/SIGILL)
- **When**: During database cleanup (Drop) after WriteBatch merge operations
- **Where**: In RocksDB C++ destructor/cleanup code
- **Environment**: Nix unstable (recent versions), likely LLVM/toolchain related
- **RocksDB version**: 0.23.0
- **Bitcode version**: 0.6

## Reproduction

```bash
# Release mode (crashes)
cargo run --release

# Debug mode (also crashes)
cargo run
```

Both crash with exit code 133 (SIGTRAP) during database cleanup.

## What the Test Does

1. Creates a RocksDB database with a custom merge operator (`hll_merge`)
2. Performs 5 WriteBatches, each with 20 merge operations
3. Verifies the merged result (cardinality = 100)
4. **Crashes during cleanup** when the DB handle is dropped

## Output

```
Running minimal RocksDB crash reproducer...
Performing WriteBatch merge operations...
  Batch 1 completed
  Batch 2 completed
  Batch 3 completed
  Batch 4 completed
  Batch 5 completed
Verifying result...
  Cardinality: 100 (expected: 100)
Test completed, cleaning up...
[SIGTRAP - Exit code 133]
```

## Configuration

The RocksDB configuration matches the failing project:
- Merge operator: `hll_merge` (associative)
- Parallelism: 1
- Max write buffer number: 2
- Write buffer size: 64MB
- WAL disabled

## Crash Location

The crash occurs after all operations complete successfully:
- ✓ All merge operations complete
- ✓ Data is read back and verified correctly
- ✗ Crashes during `DB::drop()` or cleanup

This suggests the issue is in RocksDB's cleanup/destructor code, possibly related to:
- Flushing pending merge operations
- Compaction background tasks
- Memory deallocation in the C++ layer
- FFI boundary issues with optimized code

## Next Steps

1. Test with different Nix/toolchain versions to identify the breaking change
2. Test with different RocksDB/LLVM configurations
3. Bisect nix-unstable to find which change caused the regression
4. Try building RocksDB with different compiler flags
5. Report upstream to rust-rocksdb or RocksDB projects
