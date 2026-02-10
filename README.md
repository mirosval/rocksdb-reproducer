# RocksDB Race Condition Reproducer

Minimal reproducer for a **use-after-free race condition** in RocksDB that causes SIGTRAP crashes during database cleanup.

## Quick Start

```bash
# Requires nixpkgs unstable to reproduce
cargo run --release
```

**Result**: Crashes with exit code 133 (SIGTRAP) during cleanup.

## The Bug

### Minimal Conditions Required

All of these are **necessary** to trigger the crash:

1. ✅ **Custom merge operator** - Any merge operator function
2. ✅ **WriteBatch** - At least one WriteBatch write operation
3. ✅ **WAL disabled** - `write_options.disable_wal(true)`
4. ✅ **Background flush** - Happens automatically with WAL disabled

### What Doesn't Trigger It

- ❌ Single merge operation without WriteBatch
- ❌ WAL enabled (default behavior)
- ❌ Direct `db.merge()` calls without WriteBatch
- ❌ No merge operator

## The Code

Just **40 lines** to reproduce:

```rust
use rocksdb::{DB, MergeOperands, Options, WriteBatch, WriteOptions};

fn merge_concat(_key: &[u8], existing: Option<&[u8]>, operands: &MergeOperands) -> Option<Vec<u8>> {
    let mut result = existing.map(|v| v.to_vec()).unwrap_or_default();
    for op in operands.iter() {
        result.extend_from_slice(op);
    }
    Some(result)
}

fn main() {
    let temp_dir = tempfile::tempdir().unwrap();
    let mut options = Options::default();
    options.create_if_missing(true);
    options.set_merge_operator_associative("merge", merge_concat);

    let db = DB::open(&options, temp_dir.path()).unwrap();

    let mut write_options = WriteOptions::default();
    write_options.disable_wal(true);  // Required to trigger crash

    let mut batch = WriteBatch::new();
    batch.merge(b"key", b"a");
    db.write_opt(batch, &write_options).unwrap();

    println!("Cleanup...");
    // Crash happens here during drop
}
```

## Root Cause Analysis

### The Race Condition

**Thread 0 (main)**: Closing database
```
rocksdb::DBImpl::CancelAllBackgroundWork()
rocksdb::DBImpl::CloseHelper()
rocksdb::DBImpl::CloseImpl()
rocksdb::DBImpl::~DBImpl()  // Frees TableCache resources
```

**Thread 2 (background flush)**: Still accessing freed memory
```
rocksdb::TableCache::FindTable()
rocksdb::Striped<...>::Get()  // ← Accesses freed mutex array
std::unique_ptr::operator[]()  // ← NULL pointer dereference → SIGTRAP
```

### The Crash Point

```
Thread 2 Crashed:
std::__1::unique_ptr<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex> []>::operator[]

esr: 0xf2000001 (Breakpoint) brk 1
```

All registers `x0-x12` are `0x0000000000000000` → the `unique_ptr` is accessing a freed object.

### Why WAL Disabled Triggers It

1. **WAL disabled** → WriteBatch triggers immediate background flush
2. Main thread continues and drops DB
3. Background flush thread still running
4. **Race**: Background accesses `TableCache` after it's been freed
5. **BOOM**: Use-after-free caught by libcxx bounds checking

## Environment Details

### Key Versions

```
RocksDB:      0.24.0
librocksdb:   0.17.3+10.4.2
Platform:     macOS 26.2 (ARM64)
```

## Crash Report

<details>
<summary>Full macOS Crash Report</summary>

```
-------------------------------------
Translated Report (Full Report Below)
-------------------------------------
Process:             rocksdb-reproducer [21826]
Path:                /Users/USER/*/rocksdb-reproducer
Identifier:          rocksdb-reproducer
Version:             ???
Code Type:           ARM-64 (Native)
Role:                Unspecified
Parent Process:      zsh [54903]
Coalition:           org.alacritty [809]
Responsible Process: alacritty [2064]
User ID:             501

Date/Time:           2026-02-10 08:25:49.6505 +0100
Launch Time:         2026-02-10 08:25:47.8226 +0100
Hardware Model:      Mac14,10
OS Version:          macOS 26.2 (25C56)
Release Type:        User

Crash Reporter Key:  EF53CB8A-FD00-A049-5892-75AEDA58A4C3
Incident Identifier: 9894E213-4648-4FE7-9280-1434F3CACDA6

Sleep/Wake UUID:       FA1229E9-DD44-4A60-9389-93001FB26946

Time Awake Since Boot: 160000 seconds
Time Since Wake:       575 seconds

System Integrity Protection: enabled

Triggered by Thread: 2

Exception Type:    EXC_BREAKPOINT (SIGTRAP)
Exception Codes:   0x0000000000000001, 0x0000000104bae140

Termination Reason:  Namespace SIGNAL, Code 5, Trace/BPT trap: 5
Terminating Process: exc handler [21826]


Thread 0:: main Dispatch queue: com.apple.main-thread
0   libsystem_kernel.dylib        	       0x19bd1e4f8 __psynch_cvwait + 8
1   libsystem_pthread.dylib       	       0x19bd5e0dc _pthread_cond_wait + 984
2   rocksdb-reproducer            	       0x10497bc90 rocksdb::port::CondVar::Wait() + 28
3   rocksdb-reproducer            	       0x1048abea4 rocksdb::InstrumentedCondVar::WaitInternal() + 24
4   rocksdb-reproducer            	       0x1048abe28 rocksdb::InstrumentedCondVar::Wait() + 172
5   rocksdb-reproducer            	       0x10448877c rocksdb::DBImpl::WaitForFlushMemTables(rocksdb::autovector<rocksdb::ColumnFamilyData*, 8ul> const&, rocksdb::autovector<unsigned long long const*, 8ul> const&, bool, std::__1::optional<rocksdb::FlushReason>) + 1456
6   rocksdb-reproducer            	       0x1044807ac rocksdb::DBImpl::FlushMemTable(rocksdb::ColumnFamilyData*, rocksdb::FlushOptions const&, rocksdb::FlushReason, bool) + 3664
7   rocksdb-reproducer            	       0x104485c80 rocksdb::DBImpl::FlushAllColumnFamilies(rocksdb::FlushOptions const&, rocksdb::FlushReason) + 612
8   rocksdb-reproducer            	       0x1043c61ac rocksdb::DBImpl::CancelAllBackgroundWork(bool) + 236
9   rocksdb-reproducer            	       0x1043c6ebc rocksdb::DBImpl::CloseHelper() + 212
10  rocksdb-reproducer            	       0x1043c8c28 rocksdb::DBImpl::CloseImpl() + 32
11  rocksdb-reproducer            	       0x1043c8d2c rocksdb::DBImpl::~DBImpl() + 236
12  rocksdb-reproducer            	       0x1043c9164 rocksdb::DBImpl::~DBImpl() + 28
13  rocksdb-reproducer            	       0x1043c9190 rocksdb::DBImpl::~DBImpl() + 28
14  rocksdb-reproducer            	       0x1042b7cb8 rocksdb_close + 52
15  rocksdb-reproducer            	       0x104262c10 _$LT$rocksdb..db..DBWithThreadModeInner$u20$as$u20$core..ops..drop..Drop$GT$::drop::h481b7ac5e3fc0814 + 28
16  rocksdb-reproducer            	       0x104240b10 core::ptr::drop_in_place$LT$rocksdb..db..DBWithThreadModeInner$GT$::h44c4fc5984505f2c + 24 (mod.rs:805)
17  rocksdb-reproducer            	       0x104240654 core::ptr::drop_in_place$LT$rocksdb..db..DBCommon$LT$rocksdb..db..SingleThreaded$C$rocksdb..db..DBWithThreadModeInner$GT$$GT$::hdce30b40f90a241a + 72 (mod.rs:805)
18  rocksdb-reproducer            	       0x10424c13c rocksdb_reproducer::main::h61b52a0d1e1470c9 + 1024 (main.rs:40)
19  rocksdb-reproducer            	       0x1042404ec core::ops::function::FnOnce::call_once::h264b45cd72f87168 + 20 (function.rs:250)
20  rocksdb-reproducer            	       0x104245d84 std::sys::backtrace::__rust_begin_short_backtrace::h73ed876ae4dd7e87 + 24 (backtrace.rs:160)
21  rocksdb-reproducer            	       0x10423f390 std::rt::lang_start::_$u7b$$u7b$closure$u7d$$u7d$::h49dedcc67b62022b + 28 (rt.rs:206)
22  rocksdb-reproducer            	       0x104df567c std::rt::lang_start_internal::h0662b076b027b010 + 952
23  rocksdb-reproducer            	       0x10423f368 std::rt::lang_start::h1cd1fbfe74987972 + 84 (rt.rs:205)
24  rocksdb-reproducer            	       0x10424c1ac main + 36
25  dyld                          	       0x19b995d54 start + 7184

Thread 1:
0   libsystem_kernel.dylib        	       0x19bd1e4f8 __psynch_cvwait + 8
1   libsystem_pthread.dylib       	       0x19bd5e0dc _pthread_cond_wait + 984
2   libc++.1.dylib                	       0x19bc8e754 std::__1::condition_variable::wait(std::__1::unique_lock<std::__1::mutex>&) + 32
3   rocksdb-reproducer            	       0x104b3eccc rocksdb::ThreadPoolImpl::Impl::BGThread(unsigned long) + 296
4   rocksdb-reproducer            	       0x104b3f40c rocksdb::ThreadPoolImpl::Impl::BGThreadWrapper(void*) + 248
5   rocksdb-reproducer            	       0x104b42388 decltype(std::declval<void (*)(void*)>()(std::declval<rocksdb::BGThreadMetadata*>())) std::__1::__invoke[abi:se200100]<void (*)(void*), rocksdb::BGThreadMetadata*>(void (*&&)(void*), rocksdb::BGThreadMetadata*&&) + 40
6   rocksdb-reproducer            	       0x104b4234c void std::__1::__thread_execute[abi:se200100]<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*, 2ul>(std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>&, std::__1::__tuple_indices<2ul>) + 48
7   rocksdb-reproducer            	       0x104b42088 void* std::__1::__thread_proxy[abi:se200100]<std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>>(void*) + 100
8   libsystem_pthread.dylib       	       0x19bd5dc08 _pthread_start + 136
9   libsystem_pthread.dylib       	       0x19bd58ba8 thread_start + 8

Thread 2 Crashed:
0   rocksdb-reproducer            	       0x104bae140 std::__1::unique_ptr<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex> [], std::__1::default_delete<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex> []>>::operator[][abi:se200100](unsigned long) const + 64
1   rocksdb-reproducer            	       0x104bae05c rocksdb::Striped<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex>, rocksdb::Slice, rocksdb::SliceNPHasher64>::Get(rocksdb::Slice const&, unsigned long long) + 80
2   rocksdb-reproducer            	       0x104683bc4 rocksdb::TableCache::FindTable(rocksdb::ReadOptions const&, rocksdb::FileOptions const&, rocksdb::InternalKeyComparator const&, rocksdb::FileMetaData const&, rocksdb::BasicTypedCacheInterface<rocksdb::TableReader, (rocksdb::CacheEntryRole)13, rocksdb::Cache*>::TypedHandle**, rocksdb::MutableCFOptions const&, bool, rocksdb::HistogramImpl*, bool, int, bool, unsigned long, rocksdb::Temperature) + 440
3   rocksdb-reproducer            	       0x104685588 rocksdb::TableCache::NewIterator(rocksdb::ReadOptions const&, rocksdb::FileOptions const&, rocksdb::InternalKeyComparator const&, rocksdb::FileMetaData const&, rocksdb::RangeDelAggregator*, rocksdb::MutableCFOptions const&, rocksdb::TableReader**, rocksdb::HistogramImpl*, rocksdb::TableReaderCaller, rocksdb::Arena*, bool, int, unsigned long, rocksdb::InternalKey const*, rocksdb::InternalKey const*, bool, unsigned long long const*, std::__1::unique_ptr<rocksdb::TruncatedRangeDelIterator, std::__1::default_delete<rocksdb::TruncatedRangeDelIterator>>*) + 448
4   rocksdb-reproducer            	       0x1042b2820 rocksdb::BuildTable(std::__1::basic_string<char, std::__1::char_traits<char>, std::__1::allocator<char>> const&, rocksdb::VersionSet*, rocksdb::ImmutableDBOptions const&, rocksdb::TableBuilderOptions const&, rocksdb::FileOptions const&, rocksdb::TableCache*, rocksdb::InternalIteratorBase<rocksdb::Slice>*, std::__1::vector<std::__1::unique_ptr<rocksdb::FragmentedRangeTombstoneIterator, std::__1::default_delete<rocksdb::FragmentedRangeTombstoneIterator>>, std::__1::allocator<std::__1::unique_ptr<rocksdb::FragmentedRangeTombstoneIterator, std::__1::default_delete<rocksdb::FragmentedRangeTombstoneIterator>>>>, rocksdb::FileMetaData*, std::__1::vector<rocksdb::BlobFileAddition, std::__1::allocator<rocksdb::BlobFileAddition>>*, std::__1::vector<unsigned long long, std::__1::allocator<unsigned long long>>, unsigned long long, unsigned long long, unsigned long long, rocksdb::SnapshotChecker*, bool, rocksdb::InternalStats*, rocksdb::IOStatus*, std::__1::shared_ptr<rocksdb::IOTracer> const&, rocksdb::BlobFileCreationReason, rocksdb::UnownedPtr<rocksdb::SeqnoToTimeMapping const>, rocksdb::EventLogger*, int, rocksdb::TableProperties*, rocksdb::Env::WriteLifeTimeHint, std::__1::basic_string<char, std::__1::char_traits<char>, std::__1::allocator<char>> const*, rocksdb::BlobFileCompletionCallback*, rocksdb::Version*, unsigned long long*, unsigned long long*, rocksdb::InternalStats::CompactionStats*) + 8496
5   rocksdb-reproducer            	       0x1045a5cb0 rocksdb::FlushJob::WriteLevel0Table() + 3868
6   rocksdb-reproducer            	       0x1045a215c rocksdb::FlushJob::Run(rocksdb::LogsWithPrepTracker*, rocksdb::FileMetaData*, bool*, bool*, rocksdb::ErrorHandler*) + 1268
7   rocksdb-reproducer            	       0x1044771c4 rocksdb::DBImpl::FlushMemTableToOutputFile(rocksdb::ColumnFamilyData*, rocksdb::MutableCFOptions const&, bool*, rocksdb::JobContext*, rocksdb::FlushReason, rocksdb::SuperVersionContext*, rocksdb::LogBuffer*, rocksdb::Env::Priority) + 2276
8   rocksdb-reproducer            	       0x104478430 rocksdb::DBImpl::FlushMemTablesToOutputFiles(rocksdb::autovector<rocksdb::DBImpl::BGFlushArg, 8ul> const&, bool*, rocksdb::JobContext*, rocksdb::LogBuffer*, rocksdb::Env::Priority) + 276
9   rocksdb-reproducer            	       0x10448c80c rocksdb::DBImpl::BackgroundFlush(bool*, rocksdb::JobContext*, rocksdb::LogBuffer*, rocksdb::FlushReason*, bool*, rocksdb::Env::Priority) + 2348
10  rocksdb-reproducer            	       0x10448b224 rocksdb::DBImpl::BackgroundCallFlush(rocksdb::Env::Priority) + 252
11  rocksdb-reproducer            	       0x104489b00 rocksdb::DBImpl::BGWorkFlush(void*) + 104
12  rocksdb-reproducer            	       0x104b4b300 decltype(std::declval<void (*&)(void*)>()(std::declval<void*&>())) std::__1::__invoke[abi:se200100]<void (*&)(void*), void*&>(void (*&)(void*), void*&) + 40
13  rocksdb-reproducer            	       0x104b4b2bc std::__1::__bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>, __is_valid_bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>>::value>::type std::__1::__apply_functor[abi:se200100]<void (*)(void*), std::__1::tuple<void*>, 0ul, std::__1::tuple<>>(void (*&)(void*), std::__1::tuple<void*>&, std::__1::__tuple_indices<0ul>, std::__1::tuple<>&&) + 60
14  rocksdb-reproducer            	       0x104b4b240 std::__1::__bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>, __is_valid_bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>>::value>::type std::__1::__bind<void (*&)(void*), void*&>::operator()[abi:se200100]<>() + 52
15  rocksdb-reproducer            	       0x104b4b1fc decltype(std::declval<std::__1::__bind<void (*&)(void*), void*&>&>()()) std::__1::__invoke[abi:se200100]<std::__1::__bind<void (*&)(void*), void*&>&>(std::__1::__bind<void (*&)(void*), void*&>&) + 24
16  rocksdb-reproducer            	       0x104b4b1d4 void std::__1::__invoke_void_return_wrapper<void, true>::__call[abi:se200100]<std::__1::__bind<void (*&)(void*), void*&>&>(std::__1::__bind<void (*&)(void*), void*&>&) + 24
17  rocksdb-reproducer            	       0x104b4b1ac void std::__1::__invoke_r[abi:se200100]<void, std::__1::__bind<void (*&)(void*), void*&>&>(std::__1::__bind<void (*&)(void*), void*&>&) + 24
18  rocksdb-reproducer            	       0x104b4b184 std::__1::__function::__alloc_func<std::__1::__bind<void (*&)(void*), void*&>, std::__1::allocator<std::__1::__bind<void (*&)(void*), void*&>>, void ()>::operator()[abi:se200100]() + 24
19  rocksdb-reproducer            	       0x104b4a874 std::__1::__function::__func<std::__1::__bind<void (*&)(void*), void*&>, std::__1::allocator<std::__1::__bind<void (*&)(void*), void*&>>, void ()>::operator()() + 28
20  rocksdb-reproducer            	       0x104b6a7f4 std::__1::__function::__value_func<void ()>::operator()[abi:se200100]() const + 60
21  rocksdb-reproducer            	       0x104b69eb8 std::__1::function<void ()>::operator()() const + 24
22  rocksdb-reproducer            	       0x104b3ee8c rocksdb::ThreadPoolImpl::Impl::BGThread(unsigned long) + 744
23  rocksdb-reproducer            	       0x104b3f40c rocksdb::ThreadPoolImpl::Impl::BGThreadWrapper(void*) + 248
24  rocksdb-reproducer            	       0x104b42388 decltype(std::declval<void (*)(void*)>()(std::declval<rocksdb::BGThreadMetadata*>())) std::__1::__invoke[abi:se200100]<void (*)(void*), rocksdb::BGThreadMetadata*>(void (*&&)(void*), rocksdb::BGThreadMetadata*&&) + 40
25  rocksdb-reproducer            	       0x104b4234c void std::__1::__thread_execute[abi:se200100]<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*, 2ul>(std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>&, std::__1::__tuple_indices<2ul>) + 48
26  rocksdb-reproducer            	       0x104b42088 void* std::__1::__thread_proxy[abi:se200100]<std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>>(void*) + 100
27  libsystem_pthread.dylib       	       0x19bd5dc08 _pthread_start + 136
28  libsystem_pthread.dylib       	       0x19bd58ba8 thread_start + 8


Thread 2 crashed with ARM Thread State (64-bit):
    x0: 0x0000000000000000   x1: 0x0000000000000000   x2: 0x0000000000000000   x3: 0x0000000000000000
    x4: 0x0000000000000000   x5: 0x0000000000000000   x6: 0x0000000000000000   x7: 0x0000000000000000
    x8: 0x0000000000000000   x9: 0x0000000000000000  x10: 0x0000000000000000  x11: 0x0000000000000000
   x12: 0x0000000000000000  x13: 0x0000000000000000  x14: 0x000000016bcd0eb8  x15: 0x0000000000000000
   x16: 0x0000000104bae174  x17: 0x0000000107a41720  x18: 0x0000000000000000  x19: 0x0000000ca8c7d880
   x20: 0x2feb44c7c7e8007e  x21: 0x000000016bcd3440  x22: 0x000000016bcd53e0  x23: 0x000000016bcd3218
   x24: 0x000000016bcd3578  x25: 0x0000000ca8c7d880  x26: 0x000000016bcd50a8  x27: 0x000000016bcd3240
   x28: 0x0000000ca8c5c338   fp: 0x000000016bcd0a30   lr: 0x0000000104bae134
    sp: 0x000000016bcd0a10   pc: 0x0000000104bae140 cpsr: 0x20001000
   far: 0x0000000000000000  esr: 0xf2000001 (Breakpoint) brk 1

Binary Images:
       0x10423c000 -        0x104f03fff rocksdb-reproducer (*) <e979f8b5-00d9-39da-ae0c-b6c130287f57> */rocksdb-reproducer
       0x10731c000 -        0x107327fff libiconv.2.dylib (*) <8a6effd9-8156-3a4c-82ab-801d6123e59d> /Volumes/VOLUME/*/libiconv.2.dylib
       0x107334000 -        0x107337fff libcharset.1.dylib (*) <3dea980b-b19b-31b3-ba37-26cff1320629> /Volumes/VOLUME/*/libcharset.1.dylib
       0x19bd1a000 -        0x19bd5649f libsystem_kernel.dylib (*) <548c45c8-9733-3f0d-8ef4-c06df1df2ad0> /usr/lib/system/libsystem_kernel.dylib
       0x19bd57000 -        0x19bd63abb libsystem_pthread.dylib (*) <527c4ba0-91a5-378b-b3e2-d38269ca5a66> /usr/lib/system/libsystem_pthread.dylib
       0x19b98d000 -        0x19ba2bfc3 dyld (*) <0975afba-c46b-364c-bd84-a75daa9e455a> /usr/lib/dyld
               0x0 - 0xffffffffffffffff ??? (*) <00000000-0000-0000-0000-000000000000> ???
       0x19bc6c000 -        0x19bcfeea3 libc++.1.dylib (*) <bebe1f75-49d4-32e9-9978-ff8d0e799801> /usr/lib/libc++.1.dylib

External Modification Summary:
  Calls made by other processes targeting this process:
    task_for_pid: 0
    thread_create: 0
    thread_set_state: 0
  Calls made by this process:
    task_for_pid: 0
    thread_create: 0
    thread_set_state: 0
  Calls made by all processes on this machine:
    task_for_pid: 0
    thread_create: 0
    thread_set_state: 0

VM Region Summary:
ReadOnly portion of Libraries: Total=643.9M resident=0K(0%) swapped_out_or_unallocated=643.9M(100%)
Writable regions: Total=98.5M written=240K(0%) resident=240K(0%) swapped_out=0K(0%) unallocated=98.3M(100%)

                                VIRTUAL   REGION 
REGION TYPE                        SIZE    COUNT (non-coalesced) 
===========                     =======  ======= 
Kernel Alloc Once                   32K        1 
MALLOC                            88.8M       13 
MALLOC guard page                 4112K        4 
STACK GUARD                         32K        2 
Stack                             9248K        3 
Stack Guard                       56.0M        1 
VM_ALLOCATE                         32K        2 
VM_ALLOCATE (reserved)             128K        1         reserved VM address space (unallocated)
__AUTH                              35K       13 
__AUTH_CONST                       202K       44 
__DATA                             347K       37 
__DATA_CONST                       365K       45 
__DATA_DIRTY                       152K       36 
__LINKEDIT                       625.1M        4 
__OBJC_RO                         78.4M        1 
__OBJC_RW                         2570K        1 
__TEXT                            18.7M       48 
__TPRO_CONST                       128K        2 
dyld private memory                160K        2 
page table in kernel               240K        1 
shared memory                       48K        2 
===========                     =======  ======= 
TOTAL                            884.5M      263 
TOTAL, minus reserved VM space   884.4M      263 


-----------
Full Report
-----------

{"app_name":"rocksdb-reproducer","timestamp":"2026-02-10 08:25:50.00 +0100","app_version":"","slice_uuid":"e979f8b5-00d9-39da-ae0c-b6c130287f57","build_version":"","platform":1,"share_with_app_devs":1,"is_first_party":1,"bug_type":"309","os_version":"macOS 26.2 (25C56)","roots_installed":0,"incident_id":"9894E213-4648-4FE7-9280-1434F3CACDA6","name":"rocksdb-reproducer"}
{
  "uptime" : 160000,
  "procRole" : "Unspecified",
  "version" : 2,
  "userID" : 501,
  "deployVersion" : 210,
  "modelCode" : "Mac14,10",
  "coalitionID" : 809,
  "osVersion" : {
    "train" : "macOS 26.2",
    "build" : "25C56",
    "releaseType" : "User"
  },
  "captureTime" : "2026-02-10 08:25:49.6505 +0100",
  "codeSigningMonitor" : 2,
  "incident" : "9894E213-4648-4FE7-9280-1434F3CACDA6",
  "pid" : 21826,
  "translated" : false,
  "cpuType" : "ARM-64",
  "procLaunch" : "2026-02-10 08:25:47.8226 +0100",
  "procStartAbsTime" : 4047088660177,
  "procExitAbsTime" : 4047132506507,
  "procName" : "rocksdb-reproducer",
  "procPath" : "\/Users\/USER\/*\/rocksdb-reproducer",
  "parentProc" : "zsh",
  "parentPid" : 54903,
  "coalitionName" : "org.alacritty",
  "crashReporterKey" : "EF53CB8A-FD00-A049-5892-75AEDA58A4C3",
  "appleIntelligenceStatus" : {"state":"available"},
  "developerMode" : 1,
  "responsiblePid" : 2064,
  "responsibleProc" : "alacritty",
  "codeSigningID" : "rocksdb_reproducer-0e838a95eee83ed5",
  "codeSigningTeamID" : "",
  "codeSigningFlags" : 570556929,
  "codeSigningValidationCategory" : 10,
  "codeSigningTrustLevel" : 4294967295,
  "codeSigningAuxiliaryInfo" : 0,
  "instructionByteStream" : {"beforePC":"6AcA+QABQPldAACU4QMAquAHQPniC0D5RQAAlGAAADYBAAAUAwAAFA==","atPC":"IAAg1AEAABToB0D5CAFA+ekLQPkAHQmL\/XtCqf\/DAJEBAIDSAgCA0g=="},
  "bootSessionUUID" : "524B754D-CCD6-4D19-8A7D-C52C0F621732",
  "wakeTime" : 575,
  "sleepWakeUUID" : "FA1229E9-DD44-4A60-9389-93001FB26946",
  "sip" : "enabled",
  "exception" : {"codes":"0x0000000000000001, 0x0000000104bae140","rawCodes":[1,4374323520],"type":"EXC_BREAKPOINT","signal":"SIGTRAP"},
  "termination" : {"flags":0,"code":5,"namespace":"SIGNAL","indicator":"Trace\/BPT trap: 5","byProc":"exc handler","byPid":21826},
  "os_fault" : {"process":"rocksdb-reproducer"},
  "extMods" : {"caller":{"thread_create":0,"thread_set_state":0,"task_for_pid":0},"system":{"thread_create":0,"thread_set_state":0,"task_for_pid":0},"targeted":{"thread_create":0,"thread_set_state":0,"task_for_pid":0},"warnings":0},
  "faultingThread" : 2,
  "threads" : [{"threadState":{"x":[{"value":260},{"value":0},{"value":0},{"value":0},{"value":0},{"value":160},{"value":0},{"value":0},{"value":6102429416},{"value":0},{"value":256},{"value":1099511628034},{"value":1099511628034},{"value":256},{"value":0},{"value":1099511628032},{"value":305},{"value":8760052040},{"value":0},{"value":54371141504},{"value":54371142528},{"value":8737254688,"symbolLocation":224,"symbol":"_main_thread"},{"value":0},{"value":0},{"value":0},{"value":1},{"value":256},{"value":0},{"value":0}],"flavor":"ARM_THREAD_STATE64","lr":{"value":6909452508},"cpsr":{"value":1610616832},"fp":{"value":6102429536},"sp":{"value":6102429392},"esr":{"value":1442840704,"description":"(Syscall)"},"pc":{"value":6909191416},"far":{"value":0}},"id":9452458,"name":"main","queue":"com.apple.main-thread","frames":[{"imageOffset":17656,"symbol":"__psynch_cvwait","symbolLocation":8,"imageIndex":3},{"imageOffset":28892,"symbol":"_pthread_cond_wait","symbolLocation":984,"imageIndex":4},{"imageOffset":7601296,"symbol":"rocksdb::port::CondVar::Wait()","symbolLocation":28,"imageIndex":0},{"imageOffset":6749860,"symbol":"rocksdb::InstrumentedCondVar::WaitInternal()","symbolLocation":24,"imageIndex":0},{"imageOffset":6749736,"symbol":"rocksdb::InstrumentedCondVar::Wait()","symbolLocation":172,"imageIndex":0},{"imageOffset":2410364,"symbol":"rocksdb::DBImpl::WaitForFlushMemTables(rocksdb::autovector<rocksdb::ColumnFamilyData*, 8ul> const&, rocksdb::autovector<unsigned long long const*, 8ul> const&, bool, std::__1::optional<rocksdb::FlushReason>)","symbolLocation":1456,"imageIndex":0},{"imageOffset":2377644,"symbol":"rocksdb::DBImpl::FlushMemTable(rocksdb::ColumnFamilyData*, rocksdb::FlushOptions const&, rocksdb::FlushReason, bool)","symbolLocation":3664,"imageIndex":0},{"imageOffset":2399360,"symbol":"rocksdb::DBImpl::FlushAllColumnFamilies(rocksdb::FlushOptions const&, rocksdb::FlushReason)","symbolLocation":612,"imageIndex":0},{"imageOffset":1614252,"symbol":"rocksdb::DBImpl::CancelAllBackgroundWork(bool)","symbolLocation":236,"imageIndex":0},{"imageOffset":1617596,"symbol":"rocksdb::DBImpl::CloseHelper()","symbolLocation":212,"imageIndex":0},{"imageOffset":1625128,"symbol":"rocksdb::DBImpl::CloseImpl()","symbolLocation":32,"imageIndex":0},{"imageOffset":1625388,"symbol":"rocksdb::DBImpl::~DBImpl()","symbolLocation":236,"imageIndex":0},{"imageOffset":1626468,"symbol":"rocksdb::DBImpl::~DBImpl()","symbolLocation":28,"imageIndex":0},{"imageOffset":1626512,"symbol":"rocksdb::DBImpl::~DBImpl()","symbolLocation":28,"imageIndex":0},{"imageOffset":507064,"symbol":"rocksdb_close","symbolLocation":52,"imageIndex":0},{"imageOffset":158736,"symbol":"_$LT$rocksdb..db..DBWithThreadModeInner$u20$as$u20$core..ops..drop..Drop$GT$::drop::h481b7ac5e3fc0814","symbolLocation":28,"imageIndex":0},{"imageOffset":19216,"sourceLine":805,"sourceFile":"mod.rs","symbol":"core::ptr::drop_in_place$LT$rocksdb..db..DBWithThreadModeInner$GT$::h44c4fc5984505f2c","imageIndex":0,"symbolLocation":24},{"imageOffset":18004,"sourceLine":805,"sourceFile":"mod.rs","symbol":"core::ptr::drop_in_place$LT$rocksdb..db..DBCommon$LT$rocksdb..db..SingleThreaded$C$rocksdb..db..DBWithThreadModeInner$GT$$GT$::hdce30b40f90a241a","imageIndex":0,"symbolLocation":72},{"imageOffset":65852,"sourceLine":40,"sourceFile":"main.rs","symbol":"rocksdb_reproducer::main::h61b52a0d1e1470c9","imageIndex":0,"symbolLocation":1024},{"imageOffset":17644,"sourceLine":250,"sourceFile":"function.rs","symbol":"core::ops::function::FnOnce::call_once::h264b45cd72f87168","imageIndex":0,"symbolLocation":20},{"imageOffset":40324,"sourceLine":160,"sourceFile":"backtrace.rs","symbol":"std::sys::backtrace::__rust_begin_short_backtrace::h73ed876ae4dd7e87","imageIndex":0,"symbolLocation":24},{"imageOffset":13200,"sourceLine":206,"sourceFile":"rt.rs","symbol":"std::rt::lang_start::_$u7b$$u7b$closure$u7d$$u7d$::h49dedcc67b62022b","imageIndex":0,"symbolLocation":28},{"imageOffset":12293756,"symbol":"std::rt::lang_start_internal::h0662b076b027b010","symbolLocation":952,"imageIndex":0},{"imageOffset":13160,"sourceLine":205,"sourceFile":"rt.rs","symbol":"std::rt::lang_start::h1cd1fbfe74987972","imageIndex":0,"symbolLocation":84},{"imageOffset":65964,"symbol":"main","symbolLocation":36,"imageIndex":0},{"imageOffset":36180,"symbol":"start","symbolLocation":7184,"imageIndex":5}]},{"id":9452498,"frames":[{"imageOffset":17656,"symbol":"__psynch_cvwait","symbolLocation":8,"imageIndex":3},{"imageOffset":28892,"symbol":"_pthread_cond_wait","symbolLocation":984,"imageIndex":4},{"imageOffset":141140,"symbol":"std::__1::condition_variable::wait(std::__1::unique_lock<std::__1::mutex>&)","symbolLocation":32,"imageIndex":7},{"imageOffset":9448652,"symbol":"rocksdb::ThreadPoolImpl::Impl::BGThread(unsigned long)","symbolLocation":296,"imageIndex":0},{"imageOffset":9450508,"symbol":"rocksdb::ThreadPoolImpl::Impl::BGThreadWrapper(void*)","symbolLocation":248,"imageIndex":0},{"imageOffset":9462664,"symbol":"decltype(std::declval<void (*)(void*)>()(std::declval<rocksdb::BGThreadMetadata*>())) std::__1::__invoke[abi:se200100]<void (*)(void*), rocksdb::BGThreadMetadata*>(void (*&&)(void*), rocksdb::BGThreadMetadata*&&)","symbolLocation":40,"imageIndex":0},{"imageOffset":9462604,"symbol":"void std::__1::__thread_execute[abi:se200100]<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*, 2ul>(std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>&, std::__1::__tuple_indices<2ul>)","symbolLocation":48,"imageIndex":0},{"imageOffset":9461896,"symbol":"void* std::__1::__thread_proxy[abi:se200100]<std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>>(void*)","symbolLocation":100,"imageIndex":0},{"imageOffset":27656,"symbol":"_pthread_start","symbolLocation":136,"imageIndex":4},{"imageOffset":7080,"symbol":"thread_start","symbolLocation":8,"imageIndex":4}],"threadState":{"x":[{"value":260},{"value":0},{"value":0},{"value":0},{"value":0},{"value":160},{"value":0},{"value":0},{"value":6103018936},{"value":0},{"value":0},{"value":2},{"value":2},{"value":0},{"value":0},{"value":0},{"value":305},{"value":8760052040},{"value":0},{"value":4423154656},{"value":4423154720},{"value":6103019744},{"value":0},{"value":0},{"value":0},{"value":1},{"value":256},{"value":0},{"value":0}],"flavor":"ARM_THREAD_STATE64","lr":{"value":6909452508},"cpsr":{"value":1610616832},"fp":{"value":6103019056},"sp":{"value":6103018912},"esr":{"value":1442840704,"description":"(Syscall)"},"pc":{"value":6909191416},"far":{"value":0}}},{"triggered":true,"id":9452499,"threadState":{"x":[{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":0},{"value":6103568056},{"value":0},{"value":4374323572,"symbolLocation":0,"symbol":"rocksdb::detail::FastRangeGenericImpl<unsigned long long, unsigned long>::Fn(unsigned long long, unsigned long)"},{"value":4423161632},{"value":0},{"value":54371276928},{"value":3452929164152668286},{"value":6103577664},{"value":6103585760},{"value":6103577112},{"value":6103577976},{"value":54371276928},{"value":6103584936},{"value":6103577152},{"value":54371140408}],"flavor":"ARM_THREAD_STATE64","lr":{"value":4374323508},"cpsr":{"value":536875008},"fp":{"value":6103566896},"sp":{"value":6103566864},"esr":{"value":4060086273,"description":"(Breakpoint) brk 1"},"pc":{"value":4374323520,"matchesCrashFrame":1},"far":{"value":0}},"frames":[{"imageOffset":9904448,"symbol":"std::__1::unique_ptr<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex> [], std::__1::default_delete<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex> []>>::operator[][abi:se200100](unsigned long) const","symbolLocation":64,"imageIndex":0},{"imageOffset":9904220,"symbol":"rocksdb::Striped<rocksdb::CacheAlignedWrapper<rocksdb::port::Mutex>, rocksdb::Slice, rocksdb::SliceNPHasher64>::Get(rocksdb::Slice const&, unsigned long long)","symbolLocation":80,"imageIndex":0},{"imageOffset":4488132,"symbol":"rocksdb::TableCache::FindTable(rocksdb::ReadOptions const&, rocksdb::FileOptions const&, rocksdb::InternalKeyComparator const&, rocksdb::FileMetaData const&, rocksdb::BasicTypedCacheInterface<rocksdb::TableReader, (rocksdb::CacheEntryRole)13, rocksdb::Cache*>::TypedHandle**, rocksdb::MutableCFOptions const&, bool, rocksdb::HistogramImpl*, bool, int, bool, unsigned long, rocksdb::Temperature)","symbolLocation":440,"imageIndex":0},{"imageOffset":4494728,"symbol":"rocksdb::TableCache::NewIterator(rocksdb::ReadOptions const&, rocksdb::FileOptions const&, rocksdb::InternalKeyComparator const&, rocksdb::FileMetaData const&, rocksdb::RangeDelAggregator*, rocksdb::MutableCFOptions const&, rocksdb::TableReader**, rocksdb::HistogramImpl*, rocksdb::TableReaderCaller, rocksdb::Arena*, bool, int, unsigned long, rocksdb::InternalKey const*, rocksdb::InternalKey const*, bool, unsigned long long const*, std::__1::unique_ptr<rocksdb::TruncatedRangeDelIterator, std::__1::default_delete<rocksdb::TruncatedRangeDelIterator>>*)","symbolLocation":448,"imageIndex":0},{"imageOffset":485408,"symbol":"rocksdb::BuildTable(std::__1::basic_string<char, std::__1::char_traits<char>, std::__1::allocator<char>> const&, rocksdb::VersionSet*, rocksdb::ImmutableDBOptions const&, rocksdb::TableBuilderOptions const&, rocksdb::FileOptions const&, rocksdb::TableCache*, rocksdb::InternalIteratorBase<rocksdb::Slice>*, std::__1::vector<std::__1::unique_ptr<rocksdb::FragmentedRangeTombstoneIterator, std::__1::default_delete<rocksdb::FragmentedRangeTombstoneIterator>>, std::__1::allocator<std::__1::unique_ptr<rocksdb::FragmentedRangeTombstoneIterator, std::__1::default_delete<rocksdb::FragmentedRangeTombstoneIterator>>>>, rocksdb::FileMetaData*, std::__1::vector<rocksdb::BlobFileAddition, std::__1::allocator<rocksdb::BlobFileAddition>>*, std::__1::vector<unsigned long long, std::__1::allocator<unsigned long long>>, unsigned long long, unsigned long long, unsigned long long, rocksdb::SnapshotChecker*, bool, rocksdb::InternalStats*, rocksdb::IOStatus*, std::__1::shared_ptr<rocksdb::IOTracer> const&, rocksdb::BlobFileCreationReason, rocksdb::UnownedPtr<rocksdb::SeqnoToTimeMapping const>, rocksdb::EventLogger*, int, rocksdb::TableProperties*, rocksdb::Env::WriteLifeTimeHint, std::__1::basic_string<char, std::__1::char_traits<char>, std::__1::allocator<char>> const*, rocksdb::BlobFileCompletionCallback*, rocksdb::Version*, unsigned long long*, unsigned long long*, rocksdb::InternalStats::CompactionStats*)","symbolLocation":8496,"imageIndex":0},{"imageOffset":3579056,"symbol":"rocksdb::FlushJob::WriteLevel0Table()","symbolLocation":3868,"imageIndex":0},{"imageOffset":3563868,"symbol":"rocksdb::FlushJob::Run(rocksdb::LogsWithPrepTracker*, rocksdb::FileMetaData*, bool*, bool*, rocksdb::ErrorHandler*)","symbolLocation":1268,"imageIndex":0},{"imageOffset":2339268,"symbol":"rocksdb::DBImpl::FlushMemTableToOutputFile(rocksdb::ColumnFamilyData*, rocksdb::MutableCFOptions const&, bool*, rocksdb::JobContext*, rocksdb::FlushReason, rocksdb::SuperVersionContext*, rocksdb::LogBuffer*, rocksdb::Env::Priority)","symbolLocation":2276,"imageIndex":0},{"imageOffset":2343984,"symbol":"rocksdb::DBImpl::FlushMemTablesToOutputFiles(rocksdb::autovector<rocksdb::DBImpl::BGFlushArg, 8ul> const&, bool*, rocksdb::JobContext*, rocksdb::LogBuffer*, rocksdb::Env::Priority)","symbolLocation":276,"imageIndex":0},{"imageOffset":2426892,"symbol":"rocksdb::DBImpl::BackgroundFlush(bool*, rocksdb::JobContext*, rocksdb::LogBuffer*, rocksdb::FlushReason*, bool*, rocksdb::Env::Priority)","symbolLocation":2348,"imageIndex":0},{"imageOffset":2421284,"symbol":"rocksdb::DBImpl::BackgroundCallFlush(rocksdb::Env::Priority)","symbolLocation":252,"imageIndex":0},{"imageOffset":2415360,"symbol":"rocksdb::DBImpl::BGWorkFlush(void*)","symbolLocation":104,"imageIndex":0},{"imageOffset":9499392,"symbol":"decltype(std::declval<void (*&)(void*)>()(std::declval<void*&>())) std::__1::__invoke[abi:se200100]<void (*&)(void*), void*&>(void (*&)(void*), void*&)","symbolLocation":40,"imageIndex":0},{"imageOffset":9499324,"symbol":"std::__1::__bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>, __is_valid_bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>>::value>::type std::__1::__apply_functor[abi:se200100]<void (*)(void*), std::__1::tuple<void*>, 0ul, std::__1::tuple<>>(void (*&)(void*), std::__1::tuple<void*>&, std::__1::__tuple_indices<0ul>, std::__1::tuple<>&&)","symbolLocation":60,"imageIndex":0},{"imageOffset":9499200,"symbol":"std::__1::__bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>, __is_valid_bind_return<void (*)(void*), std::__1::tuple<void*>, std::__1::tuple<>>::value>::type std::__1::__bind<void (*&)(void*), void*&>::operator()[abi:se200100]<>()","symbolLocation":52,"imageIndex":0},{"imageOffset":9499132,"symbol":"decltype(std::declval<std::__1::__bind<void (*&)(void*), void*&>&>()()) std::__1::__invoke[abi:se200100]<std::__1::__bind<void (*&)(void*), void*&>&>(std::__1::__bind<void (*&)(void*), void*&>&)","symbolLocation":24,"imageIndex":0},{"imageOffset":9499092,"symbol":"void std::__1::__invoke_void_return_wrapper<void, true>::__call[abi:se200100]<std::__1::__bind<void (*&)(void*), void*&>&>(std::__1::__bind<void (*&)(void*), void*&>&)","symbolLocation":24,"imageIndex":0},{"imageOffset":9499052,"symbol":"void std::__1::__invoke_r[abi:se200100]<void, std::__1::__bind<void (*&)(void*), void*&>&>(std::__1::__bind<void (*&)(void*), void*&>&)","symbolLocation":24,"imageIndex":0},{"imageOffset":9499012,"symbol":"std::__1::__function::__alloc_func<std::__1::__bind<void (*&)(void*), void*&>, std::__1::allocator<std::__1::__bind<void (*&)(void*), void*&>>, void ()>::operator()[abi:se200100]()","symbolLocation":24,"imageIndex":0},{"imageOffset":9496692,"symbol":"std::__1::__function::__func<std::__1::__bind<void (*&)(void*), void*&>, std::__1::allocator<std::__1::__bind<void (*&)(void*), void*&>>, void ()>::operator()()","symbolLocation":28,"imageIndex":0},{"imageOffset":9627636,"symbol":"std::__1::__function::__value_func<void ()>::operator()[abi:se200100]() const","symbolLocation":60,"imageIndex":0},{"imageOffset":9625272,"symbol":"std::__1::function<void ()>::operator()() const","symbolLocation":24,"imageIndex":0},{"imageOffset":9449100,"symbol":"rocksdb::ThreadPoolImpl::Impl::BGThread(unsigned long)","symbolLocation":744,"imageIndex":0},{"imageOffset":9450508,"symbol":"rocksdb::ThreadPoolImpl::Impl::BGThreadWrapper(void*)","symbolLocation":248,"imageIndex":0},{"imageOffset":9462664,"symbol":"decltype(std::declval<void (*)(void*)>()(std::declval<rocksdb::BGThreadMetadata*>())) std::__1::__invoke[abi:se200100]<void (*)(void*), rocksdb::BGThreadMetadata*>(void (*&&)(void*), rocksdb::BGThreadMetadata*&&)","symbolLocation":40,"imageIndex":0},{"imageOffset":9462604,"symbol":"void std::__1::__thread_execute[abi:se200100]<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*, 2ul>(std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>&, std::__1::__tuple_indices<2ul>)","symbolLocation":48,"imageIndex":0},{"imageOffset":9461896,"symbol":"void* std::__1::__thread_proxy[abi:se200100]<std::__1::tuple<std::__1::unique_ptr<std::__1::__thread_struct, std::__1::default_delete<std::__1::__thread_struct>>, void (*)(void*), rocksdb::BGThreadMetadata*>>(void*)","symbolLocation":100,"imageIndex":0},{"imageOffset":27656,"symbol":"_pthread_start","symbolLocation":136,"imageIndex":4},{"imageOffset":7080,"symbol":"thread_start","symbolLocation":8,"imageIndex":4}]}],
  "usedImages" : [
  {
    "source" : "P",
    "arch" : "arm64",
    "base" : 4364419072,
    "size" : 13402112,
    "uuid" : "e979f8b5-00d9-39da-ae0c-b6c130287f57",
    "path" : "*\/rocksdb-reproducer",
    "name" : "rocksdb-reproducer"
  },
  {
    "source" : "P",
    "arch" : "arm64",
    "base" : 4415668224,
    "size" : 49152,
    "uuid" : "8a6effd9-8156-3a4c-82ab-801d6123e59d",
    "path" : "\/Volumes\/VOLUME\/*\/libiconv.2.dylib",
    "name" : "libiconv.2.dylib"
  },
  {
    "source" : "P",
    "arch" : "arm64",
    "base" : 4415766528,
    "size" : 16384,
    "uuid" : "3dea980b-b19b-31b3-ba37-26cff1320629",
    "path" : "\/Volumes\/VOLUME\/*\/libcharset.1.dylib",
    "name" : "libcharset.1.dylib"
  },
  {
    "source" : "P",
    "arch" : "arm64e",
    "base" : 6909173760,
    "size" : 246944,
    "uuid" : "548c45c8-9733-3f0d-8ef4-c06df1df2ad0",
    "path" : "\/usr\/lib\/system\/libsystem_kernel.dylib",
    "name" : "libsystem_kernel.dylib"
  },
  {
    "source" : "P",
    "arch" : "arm64e",
    "base" : 6909423616,
    "size" : 51900,
    "uuid" : "527c4ba0-91a5-378b-b3e2-d38269ca5a66",
    "path" : "\/usr\/lib\/system\/libsystem_pthread.dylib",
    "name" : "libsystem_pthread.dylib"
  },
  {
    "source" : "P",
    "arch" : "arm64e",
    "base" : 6905450496,
    "size" : 651204,
    "uuid" : "0975afba-c46b-364c-bd84-a75daa9e455a",
    "path" : "\/usr\/lib\/dyld",
    "name" : "dyld"
  },
  {
    "size" : 0,
    "source" : "A",
    "base" : 0,
    "uuid" : "00000000-0000-0000-0000-000000000000"
  },
  {
    "source" : "P",
    "arch" : "arm64e",
    "base" : 6908461056,
    "size" : 601764,
    "uuid" : "bebe1f75-49d4-32e9-9978-ff8d0e799801",
    "path" : "\/usr\/lib\/libc++.1.dylib",
    "name" : "libc++.1.dylib"
  }
],
  "sharedCache" : {
  "base" : 6904365056,
  "size" : 5653544960,
  "uuid" : "acb998b6-263c-3634-b0a8-ae8270a116c2"
},
  "vmSummary" : "ReadOnly portion of Libraries: Total=643.9M resident=0K(0%) swapped_out_or_unallocated=643.9M(100%)\nWritable regions: Total=98.5M written=240K(0%) resident=240K(0%) swapped_out=0K(0%) unallocated=98.3M(100%)\n\n                                VIRTUAL   REGION \nREGION TYPE                        SIZE    COUNT (non-coalesced) \n===========                     =======  ======= \nKernel Alloc Once                   32K        1 \nMALLOC                            88.8M       13 \nMALLOC guard page                 4112K        4 \nSTACK GUARD                         32K        2 \nStack                             9248K        3 \nStack Guard                       56.0M        1 \nVM_ALLOCATE                         32K        2 \nVM_ALLOCATE (reserved)             128K        1         reserved VM address space (unallocated)\n__AUTH                              35K       13 \n__AUTH_CONST                       202K       44 \n__DATA                             347K       37 \n__DATA_CONST                       365K       45 \n__DATA_DIRTY                       152K       36 \n__LINKEDIT                       625.1M        4 \n__OBJC_RO                         78.4M        1 \n__OBJC_RW                         2570K        1 \n__TEXT                            18.7M       48 \n__TPRO_CONST                       128K        2 \ndyld private memory                160K        2 \npage table in kernel               240K        1 \nshared memory                       48K        2 \n===========                     =======  ======= \nTOTAL                            884.5M      263 \nTOTAL, minus reserved VM space   884.4M      263 \n",
  "legacyInfo" : {
  "threadTriggered" : {

  }
},
  "logWritingSignature" : "c63b408b613e1af42f04f725e50a48130781461d",
  "bug_type" : "309",
  "roots_installed" : 0,
  "trmStatus" : 1,
  "trialInfo" : {
  "rollouts" : [
    {
      "rolloutId" : "67d07cd6a7affa169ae21f45",
      "factorPackIds" : [

      ],
      "deploymentId" : 240000002
    },
    {
      "rolloutId" : "64b21a7351cbb02ce3442e4e",
      "factorPackIds" : [
        "6647f0f7b6a75d3dc32993e7"
      ],
      "deploymentId" : 240000042
    }
  ],
  "experiments" : [

  ]
}
}

```

</details>

