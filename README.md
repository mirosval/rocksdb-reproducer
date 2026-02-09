# RocksDB SIGTRAP Crash - Minimal Reproducer

Minimal reproducer for a SIGTRAP crash in RocksDB 0.23.0 with merge operators.

## Quick Start

```bash
cargo run --release
```

Crashes with exit code 133 (SIGTRAP) during database cleanup.

## Required Conditions

All of these conditions are **necessary** to trigger the crash:

1. **Merge operator** - A custom merge operator must be registered
2. **Multiple WriteBatches** - At least 2 separate WriteBatch operations
3. **Merge operations** - At least one merge per batch
4. **WAL disabled** - `write_options.disable_wal(true)` is crucial

## What Doesn't Trigger the Crash

- Single WriteBatch (even with many merges)
- Direct merge operations (without WriteBatch)
- WAL enabled (default)
- No merge operator

## The Code

The entire reproducer is just ~50 lines:
- Simple byte concatenation merge operator
- Two WriteBatches with one merge each
- All operations complete successfully
- Crashes during DB cleanup/drop

## Output

```
Minimal RocksDB SIGTRAP reproducer
WriteBatch 1...
WriteBatch 2...
Verify result...
Result: "ab"
Cleanup...
[Exit: 133 - SIGTRAP]
```

## Technical Details

- **RocksDB version**: 0.23.0 (librocksdb-sys 0.17.3+10.4.2)
- **Crash location**: During `DB::drop()` after all operations complete
- **Environment**: Reproducible on macOS, likely worse on Linux/Nix unstable
- **Root cause**: Likely miscompilation or FFI issue in RocksDB C++ cleanup code when WAL is disabled

## Dependencies

Minimal:
- `rocksdb = "0.23.0"`
- `tempfile = "3"`

No bitcode, no serde, no complex data structures needed!

## Next Steps

This minimal reproducer makes it much easier to:
1. Bisect to find the exact toolchain/compiler version that introduced the bug
2. Report upstream to rust-rocksdb or RocksDB
3. Debug with gdb/lldb to get C++ stack traces
4. Test potential fixes
