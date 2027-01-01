// Names as numbers: each text once, for all files of a program. Two names are the same if their ids are.
//
// The first 16 bytes of a name are its key, as two numbers. So a name of up to 16 bytes is found without a look at
// its text. The hash table has only ids: it is small enough for the first cache, and a new one costs little. A table
// only grows: a file that is lexed again gives its names the ids they had.

// How many bytes are looked at together in the lexer: 16, 32 or 64.
pub comptime let WIDTH: usize = 32

// No name, which is also an empty slot.
pub comptime let NO_NAME: u32 = 0

// The keywords have the ids from 1 on, in this order. Those from `break` on can end a statement.
pub comptime let KEYWORD_COUNT: u32 = 31
pub comptime let FIRST_ENDING: u32 = 27
comptime let KEYWORDS: Array[Str, 31] = [
    "fn", "let", "var", "type", "enum", "trait", "impl", "for", "in", "while", "loop", "if", "else", "match", "use", "pub",
    "move", "inout", "comptime", "defer", "errdefer", "unsafe", "extern", "par", "task_group", "cancel_shield",
    "break", "continue", "return", "true", "false",
]

// The names behind them that the program cannot declare, from `self` on. For the lexer they are names: `self` and `Self`
// name something, and the others are kept free for later.
comptime let RESERVED: Array[Str, 14] = [
    "self", "Self", "ensures", "async", "await", "as", "const", "static", "where", "yield", "try", "mod", "dyn", "macro",
]
pub comptime let SELF: u32 = 32
pub comptime let SELF_TYPE: u32 = 33
pub comptime let CONST: u32 = 38
pub comptime let LAST_RESERVED: u32 = 45

// Words that start something only in front of certain tokens, and are names everywhere else. What is planned stays possible: in
// `select { .. }` and `timeout(d) { .. }` a `{` is on the line of the word, and no `{` follows a name but behind `if`, `while`,
// `match` and `in`. There the word is the name, and such a block needs `( )` around it.
comptime let WORDS: Array[Str, 4] = ["region", "vector", "select", "timeout"]
pub comptime let REGION_WORD: u32 = 46
pub comptime let VECTOR: u32 = 47
pub comptime let SELECT: u32 = 48

// And names that the parser looks for, and from `std` on the type checker.
comptime let KNOWN: Array[Str, 414] = [
    "_", "str", "mut", "Sendable", "Sync",
    "bool", "char", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64",
    "checked", "requires", "width", "grain", "reduce", "min", "max", "fast_math", "relaxed",
    "println", "print", "format", "vec", "assert",
    "align", "c", "cold", "derive", "export", "link", "multiversion", "reference", "reference_case", "soa", "test", "lang",
    "noinline", "main", "struct",
    "std", "core", "Slice", "SliceMut", "Array", "Simd", "Mask", "Ptr", "Str", "Never", "f16", "bf16", "f128", "i256", "u256",
    "Some", "None", "Ok", "Err",
    "Io", "Box", "Mutex", "RwLock", "MutexGuard", "RwLockReadGuard", "RwLockWriteGuard", "second_class",
    "Eq", "Ord", "Hash", "Show", "Debug", "Clone", "Copy", "Drop",
    "clone", "drop", "Index", "SimdElem",
    "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "Not", "Shl", "Shr", "Neg",
    "UnsafeCell", "MutElem", "SliceMutIter", "MapIterMut", "region_ref", "__Lent",
    "Option", "Result", "String", "List", "abort",
    "sqrt", "ptr_of", "cold_path", "compile_error", "par_set_threads", "par_num_threads", "thread_spawn", "args",
    "Bytes", "Deque", "as_str", "as_slice", "Iter", "iter", "next", "into_iter", "len", "__shield_open",
    "__slice_raw_ptr", "__slice_mut_raw_ptr", "__slice_len", "__slice_mut_len", "__ptr_read_at", "__ptr_offset_usize",
    "add", "sub", "mul", "div", "rem", "bitand", "bitor", "bitxor", "not", "shl", "shr", "neg", "eq", "lt", "index", "value", "swap_remove", "filled", "new", "BlockingIo", "EventedIo", "from_utf8", "env",
    "is_empty", "capacity", "reserve", "push", "pop", "set", "swap", "truncate", "clear", "with_capacity",
    "get", "contains_key", "remove", "contains", "get_str", "contains_key_str", "remove_str", "contains_str", "Map", "Set",
    "with_ref", "with_mut", "get_mut", "make_mut", "start", "spawn", "alloc", "alloc_id", "alloc_slice", "Region",
    "write_format", "eprint", "eprintln", "show", "debug", "wait", "cancel", "is_done", "read_with", "byte_len",
    "map", "filter", "enumerate", "zip", "take", "skip", "chain", "fold", "sum", "count", "any", "all", "find", "collect",
    "null", "from_addr", "is_null", "addr", "cast", "read", "write", "offset",
    "MapAdapter", "FilterAdapter", "EnumerateAdapter", "ZipAdapter", "TakeAdapter", "SkipAdapter", "ChainAdapter", "__iter_fold", "__iter_count",
    "__iter_sum_i32", "__iter_sum_i64", "__iter_sum_u64", "__iter_sum_usize", "__iter_sum_f32", "__iter_sum_f64", "__iter_any", "__iter_all", "__iter_find",
    "__iter_collect_list", "__iter_collect_set", "__iter_collect_map", "__iter_collect_string",
    "push_str", "hash", "__hash_combine", "__variant_of",
    "to_string", "__line_new", "__line_str", "__line_string", "__line_quoted_string", "__line_quoted", "__line_padded", "__line_show",
    "__line_debug", "__line_base", "__line_float", "__line_end", "__fmt_u64_base", "__fmt_u128_base", "__fmt_f64", "__fmt_pad_in_place",
    "RegionBox", "RegionId", "Handle", "ThreadScope", "TaskGroup", "Chars", "Lines", "Split",
    "Rc", "Arc", "Pool", "JoinHandle", "Task", "__slot_addr", "__is_unique", "__make_unique", "__push_handle",
    "__new", "__reset",
    "chunks_mut", "split_at_offsets_mut", "cancel_all", "__task_group_new", "Copyable",
    "splat", "from", "load", "load_unchecked", "store", "store_unchecked", "min_fast", "max_fast", "abs", "approx_recip_sqrt", "approx_recip", "floor",
    "ceil", "round", "mul_add", "product", "reduce_min", "reduce_max", "shuffle", "table_lookup_16", "table_lookup_16_fast", "to_bitmask",
    "as_ptr", "as_slice_mut", "iter_mut", "retain", "insert", "shrink", "first", "last", "sort", "sort_unstable", "sort_by", "sort_unstable_by", "sort_by_key",
    "__soa_iter", "__soa_get", "__soa_first", "__soa_last", "__soa_sort_key_perm", "__soa_reverse_col", "__soa_gather_col",
    "avx2", "avx512", "tol", "_errno", "__pool_set_threads", "__pool_num_threads",
    "__mem_forget", "__mem_write", "__ptr_write", "__cancels", "__uses_cancel",
    "__task_park", "__block_on", "__group_new", "__group_wait", "__par_for", "__par_reduce", "__jobs_new", "__task_new", "__task_start",
    "__cell_new", "__cell_done", "__cell_give",
    "__ptr_alloc", "__ptr_realloc", "__ptr_dealloc", "__ptr_drop_in_place", "__ptr_copy_nonoverlapping", "__mem_alloc", "__mem_dealloc", "owns_memory", "__mem_drop_in_place",
    "__slice_from_parts", "__slice_mut_from_parts",
    "ListIntoIter", "MapIntoIter", "__sync_addr_of", "__thread_blocks",
    "__alloc", "__alloc_zeroed", "__realloc", "__dealloc",
    "position", "filter_map", "take_while", "step_by", "FilterMapAdapter", "TakeWhileAdapter", "StepByAdapter", "__iter_position", "__iter_min", "__iter_max",
    "Id", "Table", "__id_from",
    "Encode", "Decode", "encode", "decode", "name", "__encode_list", "__encode_item", "__encode_list_end", "__encode_fields", "__encode_field", "__encode_fields_end", "__encode_variant", "__encode_value", "__encode_variant_end",
    "__decode_list", "__value_of_list", "__end_of_list", "__decode_fields", "__decode_next", "__decode_which", "__decode_field", "__field_there", "__field_or_none", "__decode_variant", "__decode_values", "__decode_value", "__decode_values_end",
    "union", "__encode_unit", "__decode_unit",
]

// The methods that turn one number into another, behind them: each of these for `char` and the types from `i8` to `f64`.
comptime let CASTS: Array[Str, 4] = ["to_", "wrapping_to_", "truncated_to_", "try_to_"]
pub comptime let CAST_TYPES: u32 = 15
pub comptime let AVX2: u32 = 379
pub comptime let AVX512: u32 = 380
pub comptime let TOL: u32 = 381
// Std declares this C function on Windows only.
pub comptime let ERRNO: u32 = 382
pub comptime let POOL_SET_THREADS: u32 = 383
pub comptime let UNION: u32 = 461
pub comptime let ENCODE_UNIT: u32 = 462
pub comptime let DECODE_UNIT: u32 = 463
pub comptime let FIRST_CAST: u32 = 464
pub comptime let LAST_CAST: u32 = 523
pub comptime let UNDERSCORE: u32 = 50
pub comptime let STR: u32 = 51
pub comptime let MUT: u32 = 52
pub comptime let SENDABLE: u32 = 53
pub comptime let SYNC: u32 = 54
pub comptime let BOOL: u32 = 55
pub comptime let F64: u32 = 70
pub comptime let CHECKED: u32 = 71
pub comptime let REQUIRES: u32 = 72
pub comptime let WIDTH_OPTION: u32 = 73
pub comptime let GRAIN: u32 = 74
pub comptime let REDUCE: u32 = 75
pub comptime let MIN: u32 = 76
pub comptime let MAX: u32 = 77
pub comptime let FAST_MATH: u32 = 78
pub comptime let RELAXED: u32 = 79
pub comptime let PRINTLN: u32 = 80
pub comptime let PRINT: u32 = 81
pub comptime let FORMAT: u32 = 82
pub comptime let VEC: u32 = 83
pub comptime let ASSERT: u32 = 84
// From `align` to `noinline`, and `fast_math`, are the attributes of items.
pub comptime let ALIGN: u32 = 85
pub comptime let C: u32 = 86
pub comptime let COLD: u32 = 87
pub comptime let DERIVE: u32 = 88
pub comptime let EXPORT: u32 = 89
pub comptime let LINK: u32 = 90
pub comptime let MULTIVERSION: u32 = 91
pub comptime let REFERENCE: u32 = 92
pub comptime let REFERENCE_CASE: u32 = 93
pub comptime let SOA: u32 = 94
pub comptime let TEST: u32 = 95
pub comptime let LANG: u32 = 96
pub comptime let NOINLINE: u32 = 97
pub comptime let MAIN: u32 = 98
pub comptime let STRUCT: u32 = 99
pub comptime let STD: u32 = 100
pub comptime let CORE: u32 = 101
// From `Slice` to `Str` are built-in types, as those of `is_primitive`.
pub comptime let SLICE: u32 = 102
pub comptime let STR_TYPE: u32 = 108
pub comptime let NEVER: u32 = 109
// From `f16` to `u256` may be types of a later version.
pub comptime let F16: u32 = 110
pub comptime let U256: u32 = 114
// The variants that stand alone.
pub comptime let SOME: u32 = 115
pub comptime let NONE_VARIANT: u32 = 116
pub comptime let OK: u32 = 117
pub comptime let ERR: u32 = 118
pub comptime let IO: u32 = 119
pub comptime let BOX: u32 = 120
pub comptime let MUTEX: u32 = 121
pub comptime let RW_LOCK: u32 = 122
// Up to the guard for writing.
pub comptime let MUTEX_GUARD: u32 = 123
pub comptime let READ_GUARD: u32 = 124
pub comptime let WRITE_GUARD: u32 = 125
pub comptime let SECOND_CLASS: u32 = 126
// From `Eq` to `Copy` are the traits of `@derive`, and `Id`.
pub comptime let EQ: u32 = 127
pub comptime let ORD: u32 = 128
pub comptime let HASH: u32 = 129
pub comptime let SHOW: u32 = 130
pub comptime let DEBUG: u32 = 131
pub comptime let CLONE: u32 = 132
pub comptime let COPY: u32 = 133
pub comptime let DROP: u32 = 134
pub comptime let CLONE_METHOD: u32 = 135
pub comptime let DROP_METHOD: u32 = 136
pub comptime let INDEX: u32 = 137
pub comptime let SIMD_ELEM: u32 = 138
// From `Add` to `Rem` for numbers, and from `BitAnd` to `Not` for integers and `bool`.
pub comptime let ADD: u32 = 139
pub comptime let REM: u32 = 143
pub comptime let BIT_AND: u32 = 144
pub comptime let NOT: u32 = 147
pub comptime let SHL: u32 = 148
pub comptime let SHR: u32 = 149
pub comptime let NEG: u32 = 150
pub comptime let UNSAFE_CELL: u32 = 151
pub comptime let MUT_ELEM: u32 = 152
pub comptime let SLICE_MUT_ITER: u32 = 153
pub comptime let MAP_ITER_MUT: u32 = 154
pub comptime let REGION_REF: u32 = 155
pub comptime let LENT: u32 = 156
pub comptime let OPTION: u32 = 157
pub comptime let RESULT: u32 = 158
pub comptime let STRING: u32 = 159
pub comptime let LIST: u32 = 160
pub comptime let ABORT: u32 = 161
// From `sqrt` to `thread_spawn`, and `assert`, are functions that the compiler knows.
pub comptime let SQRT: u32 = 162
pub comptime let PTR_OF: u32 = 163
pub comptime let COLD_PATH: u32 = 164
pub comptime let COMPILE_ERROR: u32 = 165
pub comptime let PAR_SET_THREADS: u32 = 166
pub comptime let PAR_NUM_THREADS: u32 = 167
pub comptime let THREAD_SPAWN: u32 = 168
pub comptime let ARGS: u32 = 169
pub comptime let BYTES: u32 = 170
pub comptime let DEQUE: u32 = 171
pub comptime let AS_STR: u32 = 172
pub comptime let AS_SLICE: u32 = 173
pub comptime let ITER_TRAIT: u32 = 174
pub comptime let ITER: u32 = 175
pub comptime let NEXT: u32 = 176
pub comptime let INTO_ITER: u32 = 177
pub comptime let LEN: u32 = 178
pub comptime let SHIELD_OPEN: u32 = 179
pub comptime let SLICE_RAW_PTR: u32 = 180
pub comptime let SLICE_MUT_RAW_PTR: u32 = 181
pub comptime let SLICE_LEN: u32 = 182
pub comptime let SLICE_MUT_LEN: u32 = 183
pub comptime let PTR_READ_AT: u32 = 184
pub comptime let PTR_OFFSET_USIZE: u32 = 185
// From `add` to `neg` are the methods of the traits from `Add` to `Neg`.
pub comptime let ADD_METHOD: u32 = 186
pub comptime let EQ_METHOD: u32 = 198
pub comptime let LT_METHOD: u32 = 199
pub comptime let INDEX_METHOD: u32 = 200
pub comptime let VALUE: u32 = 201
pub comptime let SWAP_REMOVE: u32 = 202
pub comptime let FILLED: u32 = 203
pub comptime let NEW: u32 = 204
pub comptime let BLOCKING_IO: u32 = 205
pub comptime let EVENTED_IO: u32 = 206
pub comptime let FROM_UTF8: u32 = 207
pub comptime let ENV: u32 = 208
// With `len`, from `is_empty` to `with_capacity` are the methods that a `List` of a `@soa` type has.
pub comptime let IS_EMPTY: u32 = 209
pub comptime let CAPACITY: u32 = 210
pub comptime let RESERVE: u32 = 211
pub comptime let PUSH: u32 = 212
pub comptime let POP: u32 = 213
pub comptime let SET_METHOD: u32 = 214
pub comptime let SWAP: u32 = 215
pub comptime let TRUNCATE: u32 = 216
pub comptime let WITH_CAPACITY: u32 = 218
// Four methods of maps and sets, and what they are called with a `Str` for a key that is a `String`.
pub comptime let GET: u32 = 219
pub comptime let CLEAR: u32 = 217
pub comptime let CONTAINS_KEY: u32 = 220
pub comptime let REMOVE: u32 = 221
pub comptime let CONTAINS: u32 = 222
pub comptime let GET_STR: u32 = 223
pub comptime let MAP: u32 = 227
pub comptime let SET: u32 = 228
// From `with_ref` to `alloc_slice` are methods of std with rules of their own.
pub comptime let WITH_REF: u32 = 229
pub comptime let WITH_MUT: u32 = 230
pub comptime let GET_MUT: u32 = 231
pub comptime let MAKE_MUT: u32 = 232
pub comptime let START: u32 = 233
pub comptime let SPAWN: u32 = 234
pub comptime let ALLOC: u32 = 235
pub comptime let ALLOC_SLICE: u32 = 237
pub comptime let REGION: u32 = 238
pub comptime let WRITE_FORMAT: u32 = 239
pub comptime let EPRINT: u32 = 240
pub comptime let EPRINTLN: u32 = 241
pub comptime let SHOW_METHOD: u32 = 242
pub comptime let DEBUG_METHOD: u32 = 243
pub comptime let BYTE_LEN: u32 = 248
// From `map` to `collect` are the methods that every iterator has.
pub comptime let FIRST_OF_ITER: u32 = 249
pub comptime let MAP_METHOD: u32 = 249
pub comptime let FILTER: u32 = 250
pub comptime let ENUMERATE: u32 = 251
pub comptime let ZIP: u32 = 252
pub comptime let TAKE: u32 = 253
pub comptime let SKIP: u32 = 254
pub comptime let CHAIN: u32 = 255
pub comptime let FOLD: u32 = 256
pub comptime let SUM: u32 = 257
pub comptime let COUNT: u32 = 258
pub comptime let ANY: u32 = 259
pub comptime let ALL: u32 = 260
pub comptime let COLLECT: u32 = 262
pub comptime let LAST_OF_ITER: u32 = 262
// The functions and methods of raw pointers.
pub comptime let NULL: u32 = 263
pub comptime let FROM_ADDR: u32 = 264
pub comptime let IS_NULL: u32 = 265
pub comptime let ADDR: u32 = 266
pub comptime let CAST: u32 = 267
pub comptime let READ: u32 = 268
pub comptime let WRITE: u32 = 269
pub comptime let OFFSET: u32 = 270
// What the methods of iterators make or call. The sums are for `i32`, `i64`, `u64`, `usize`, `f32` and `f64`; behind `any` are `all` and
// `find`; and what collects makes a `List`, `Set`, `Map` or `String`.
pub comptime let MAP_ADAPTER: u32 = 271
pub comptime let FILTER_ADAPTER: u32 = 272
pub comptime let ENUMERATE_ADAPTER: u32 = 273
pub comptime let ZIP_ADAPTER: u32 = 274
pub comptime let TAKE_ADAPTER: u32 = 275
pub comptime let SKIP_ADAPTER: u32 = 276
pub comptime let CHAIN_ADAPTER: u32 = 277
pub comptime let ITER_FOLD: u32 = 278
pub comptime let ITER_COUNT: u32 = 279
pub comptime let ITER_SUM: u32 = 280
pub comptime let ITER_ANY: u32 = 286
pub comptime let ITER_COLLECT: u32 = 289
pub comptime let PUSH_STR: u32 = 293
pub comptime let HASH_METHOD: u32 = 294
pub comptime let HASH_COMBINE: u32 = 295
// The number of the variant that a value has, for the methods of `@derive`. No program can call it.
pub comptime let VARIANT_OF: u32 = 296
pub comptime let TO_STRING: u32 = 297
// The functions that write the parts of an f-string: to a line that is printed, or to a `String`.
pub comptime let LINE_NEW: u32 = 298
pub comptime let LINE_STR: u32 = 299
pub comptime let LINE_STRING: u32 = 300
pub comptime let LINE_QUOTED_STRING: u32 = 301
pub comptime let LINE_QUOTED: u32 = 302
pub comptime let LINE_PADDED: u32 = 303
pub comptime let LINE_SHOW: u32 = 304
pub comptime let LINE_DEBUG: u32 = 305
pub comptime let LINE_BASE: u32 = 306
pub comptime let LINE_FLOAT: u32 = 307
pub comptime let LINE_END: u32 = 308
pub comptime let FMT_U64_BASE: u32 = 309
pub comptime let FMT_U128_BASE: u32 = 310
pub comptime let FMT_F64: u32 = 311
pub comptime let FMT_PAD: u32 = 312
// Types of std that the check of loans knows.
pub comptime let REGION_BOX: u32 = 313
pub comptime let REGION_ID: u32 = 314
pub comptime let HANDLE: u32 = 315
pub comptime let THREAD_SCOPE: u32 = 316
pub comptime let TASK_GROUP: u32 = 317
pub comptime let RC: u32 = 321
pub comptime let ARC: u32 = 322
pub comptime let POOL: u32 = 323
pub comptime let JOIN_HANDLE: u32 = 324
pub comptime let TASK: u32 = 325
pub comptime let SLOT_ADDR: u32 = 326
pub comptime let IS_UNIQUE: u32 = 327
pub comptime let MAKE_UNIQUE: u32 = 328
pub comptime let PUSH_HANDLE: u32 = 329
pub comptime let REGION_NEW: u32 = 330
pub comptime let REGION_RESET: u32 = 331
pub comptime let CHUNKS_MUT: u32 = 332
pub comptime let SPLIT_AT_OFFSETS_MUT: u32 = 333
pub comptime let CANCEL_ALL: u32 = 334
pub comptime let TASK_GROUP_NEW: u32 = 335
// The name of `Clone` before, for the hint of an error.
pub comptime let COPYABLE: u32 = 336
// The functions and methods of `Simd` and `Mask`, from `splat` to `to_bitmask`. Others have the names of other methods.
pub comptime let SPLAT: u32 = 337
pub comptime let FROM: u32 = 338
pub comptime let LOAD: u32 = 339
pub comptime let LOAD_UNCHECKED: u32 = 340
pub comptime let STORE: u32 = 341
pub comptime let STORE_UNCHECKED: u32 = 342
pub comptime let MIN_FAST: u32 = 343
pub comptime let MAX_FAST: u32 = 344
pub comptime let ABS: u32 = 345
pub comptime let APPROX_RECIP_SQRT: u32 = 346
pub comptime let APPROX_RECIP: u32 = 347
pub comptime let FLOOR: u32 = 348
pub comptime let CEIL: u32 = 349
pub comptime let ROUND: u32 = 350
pub comptime let MUL_ADD: u32 = 351
pub comptime let PRODUCT: u32 = 352
pub comptime let REDUCE_MIN: u32 = 353
pub comptime let REDUCE_MAX: u32 = 354
pub comptime let SHUFFLE: u32 = 355
pub comptime let TABLE_LOOKUP_16: u32 = 356
pub comptime let TABLE_LOOKUP_16_FAST: u32 = 357
pub comptime let TO_BITMASK: u32 = 358
// Methods of lists that those of a `@soa` type have in another way, or not at all, and what std has for them.
pub comptime let AS_PTR: u32 = 359
pub comptime let AS_SLICE_MUT: u32 = 360
pub comptime let ITER_MUT: u32 = 361
pub comptime let FIRST: u32 = 365
pub comptime let LAST: u32 = 366
pub comptime let SORT: u32 = 367
pub comptime let SORT_UNSTABLE: u32 = 368
pub comptime let SORT_BY: u32 = 369
pub comptime let SORT_UNSTABLE_BY: u32 = 370
pub comptime let SORT_BY_KEY: u32 = 371
pub comptime let SOA_ITER: u32 = 372
pub comptime let SOA_GET: u32 = 373
pub comptime let SOA_FIRST: u32 = 374
pub comptime let SOA_LAST: u32 = 375
pub comptime let SOA_SORT_KEY_PERM: u32 = 376
pub comptime let SOA_REVERSE_COL: u32 = 377
pub comptime let SOA_GATHER_COL: u32 = 378
pub comptime let MEM_FORGET: u32 = 385
pub comptime let MEM_WRITE: u32 = 386
pub comptime let PTR_WRITE: u32 = 387
pub comptime let CANCELS: u32 = 388
pub comptime let USES_CANCEL: u32 = 389
// What a function that waits needs, then a `par for` or task group, then a thread or task with a result: `TASK_PARK` calls none of them.
pub comptime let TASK_PARK: u32 = 390
pub comptime let BLOCK_ON: u32 = 391
pub comptime let PAR_FOR: u32 = 394
pub comptime let CELL_NEW: u32 = 399
pub comptime let CELL_GIVE: u32 = 401
pub comptime let PTR_ALLOC: u32 = 402
pub comptime let PTR_REALLOC: u32 = 403
pub comptime let PTR_DEALLOC: u32 = 404
pub comptime let PTR_DROP_IN_PLACE: u32 = 405
pub comptime let PTR_COPY_NONOVERLAPPING: u32 = 406
pub comptime let MEM_ALLOC: u32 = 407
pub comptime let MEM_DEALLOC: u32 = 408
pub comptime let OWNS_MEMORY: u32 = 409
pub comptime let MEM_DROP_IN_PLACE: u32 = 410
pub comptime let SLICE_FROM_PARTS: u32 = 411
pub comptime let SLICE_MUT_FROM_PARTS: u32 = 412
pub comptime let LIST_INTO_ITER: u32 = 413
pub comptime let MAP_INTO_ITER: u32 = 414
pub comptime let SYNC_ADDR_OF: u32 = 415
pub comptime let THREAD_BLOCKS: u32 = 416
// Of std, for all that needs memory.
pub comptime let MEMORY_ALLOC: u32 = 417
pub comptime let MEMORY_ALLOC_ZEROED: u32 = 418
pub comptime let MEMORY_REALLOC: u32 = 419
pub comptime let MEMORY_DEALLOC: u32 = 420
// More methods of every iterator, with what they make or call. `MIN` and `MAX` are two of them.
pub comptime let POSITION: u32 = 421
pub comptime let FILTER_MAP: u32 = 422
pub comptime let TAKE_WHILE: u32 = 423
pub comptime let STEP_BY: u32 = 424
pub comptime let FILTER_MAP_ADAPTER: u32 = 425
pub comptime let ITER_POSITION: u32 = 428
pub comptime let ITER_MIN: u32 = 429
pub comptime let ITER_MAX: u32 = 430
pub comptime let ID: u32 = 431
pub comptime let TABLE: u32 = 432
pub comptime let ID_FROM: u32 = 433
// For `@derive(Encode, Decode)`, with the functions of `std/data.ks` that a derived body calls.
pub comptime let ENCODE: u32 = 434
pub comptime let DECODE: u32 = 435
pub comptime let ENCODE_METHOD: u32 = 436
pub comptime let DECODE_METHOD: u32 = 437
pub comptime let NAME: u32 = 438
pub comptime let ENCODE_LIST: u32 = 439
pub comptime let ENCODE_ITEM: u32 = 440
pub comptime let ENCODE_LIST_END: u32 = 441
pub comptime let ENCODE_FIELDS: u32 = 442
pub comptime let ENCODE_FIELD: u32 = 443
pub comptime let ENCODE_FIELDS_END: u32 = 444
pub comptime let ENCODE_VARIANT: u32 = 445
pub comptime let ENCODE_VALUE: u32 = 446
pub comptime let ENCODE_VARIANT_END: u32 = 447
pub comptime let DECODE_LIST: u32 = 448
pub comptime let VALUE_OF_LIST: u32 = 449
pub comptime let END_OF_LIST: u32 = 450
pub comptime let DECODE_FIELDS: u32 = 451
pub comptime let DECODE_NEXT: u32 = 452
pub comptime let DECODE_WHICH: u32 = 453
pub comptime let DECODE_FIELD: u32 = 454
pub comptime let FIELD_THERE: u32 = 455
pub comptime let FIELD_OR_NONE: u32 = 456
pub comptime let DECODE_VARIANT: u32 = 457
pub comptime let DECODE_VALUES: u32 = 458
pub comptime let DECODE_VALUE: u32 = 459
pub comptime let DECODE_VALUES_END: u32 = 460
pub comptime let CHARS: u32 = 318
pub comptime let LINES: u32 = 319
pub comptime let SPLIT: u32 = 320

// Whether a name can only be used and not declared.
pub fn is_reserved(id: u32) -> bool {
    id > KEYWORD_COUNT && id <= LAST_RESERVED
}

// Whether this is a type like `i64`, whose name starts with a small letter.
// The traits of `@derive` that give a type an impl. `Copy` gives it that of `Clone`.
pub comptime let DERIVED: Array[u32, 9] = [EQ, ORD, HASH, SHOW, DEBUG, CLONE, ID, ENCODE, DECODE]

pub fn is_derived(id: u32) -> bool {
    (id >= EQ && id <= CLONE) || id == ID || is_data(id)
}

// The two whose method is for any format.
pub fn is_data(id: u32) -> bool {
    id == ENCODE || id == DECODE
}

pub fn is_primitive(id: u32) -> bool {
    id >= BOOL && id <= F64
}

@derive(Copy)
type Key {
    low: u64,
    high: u64, // the highest bit is set for more than 16 bytes, which no name of ASCII has
}

@derive(Copy)
type Place {
    start: u32,
    len: u32,
}

pub type Names {
    slots: List[u32], // ids; a power of two, at most half of them full
    shift: u64, // of a hash, to get a slot
    keys: List[Key], // of each id
    places: List[Place], // of each id, in `text`
    text: String,
}

// What is left of the bytes 0..8 and 8..16 for a name of `len` bytes.
fn key_masks(from: usize) -> Array[u64, 32] {
    var masks: Array[u64, 32] = Array.filled(!0u64)
    for len in 0..32usize {
        if len < from {
            masks[len] = 0
        } else if len < from + 8 {
            masks[len] = (1u64 << ((len - from) * 8).to_u64()) - 1
        }
    }
    masks
}

comptime let LOW_MASKS: Array[u64, 32] = key_masks(0)
comptime let HIGH_MASKS: Array[u64, 32] = key_masks(8)

// `WIDTH` bytes from `at` on, with zeros behind the end.
pub fn load(bytes: Slice[u8], at: usize) -> Simd[u8, WIDTH] {
    if bytes.len() >= WIDTH && at <= bytes.len() - WIDTH { Simd[u8, WIDTH].load(bytes, at) } else { load_end(bytes, at) }
}

@cold
fn load_end(bytes: Slice[u8], at: usize) -> Simd[u8, WIDTH] {
    var part: Array[u8, WIDTH] = Array.filled(0)
    for i in 0..WIDTH {
        if at + i < bytes.len() { part[i] = bytes[at + i] }
    }
    Simd[u8, WIDTH].load(part, 0)
}

// 8 bytes from `at` on, with zeros behind the end.
pub fn word(bytes: Slice[u8], at: usize) -> u64 {
    if bytes.len() >= 8 && at <= bytes.len() - 8 { u64.from_le_bytes(bytes, at) } else { word_end(bytes, at) }
}

@cold
fn word_end(bytes: Slice[u8], at: usize) -> u64 {
    var value = 0u64
    for i in 0..8usize {
        if at + i < bytes.len() { value = value | bytes[at + i].to_u64() << (i * 8).to_u64() }
    }
    value
}

// Bit `k` is set if byte `k` is no letter, digit or `_`.
fn no_name_bits(v: Simd[u8, WIDTH]) -> u64 {
    let lower = (v | Simd[u8, WIDTH].splat(32u8)) - Simd[u8, WIDTH].splat(97u8)
    let digit = v - Simd[u8, WIDTH].splat(48u8)
    let is_name = (lower < Simd[u8, WIDTH].splat(26u8)) | (digit < Simd[u8, WIDTH].splat(10u8)) | (v == Simd[u8, WIDTH].splat(95u8))
    (!is_name).to_bitmask()
}

// The upper bits are the good ones.
fn mix(low: u64, high: u64) -> u64 {
    (low ^ high.wrapping_mul(0x9E3779B97F4A7C15u64)).wrapping_mul(0xD6E8FEB86659FD93u64)
}

// The same with good bits everywhere, for a hash of more than two words.
pub fn mix_all(low: u64, high: u64) -> u64 {
    let h = mix(low, high)
    h ^ h >> 32u64
}

impl Names {
    pub fn new() -> Names {
        var names = Names(
            slots: List[u32].filled(8192, NO_NAME),
            shift: 51,
            keys: List[Key].with_capacity(2048),
            places: List[Place].with_capacity(2048),
            text: String.with_capacity(16384),
        )
        names.places.push(Place(start: 0, len: 0))
        // The key of an empty slot, which no name has.
        names.keys.push(Key(low: 0, high: !0u64))
        for word in KEYWORDS[..] { let _ = names.intern(word.as_bytes(), 0) }
        for word in RESERVED[..] { let _ = names.intern(word.as_bytes(), 0) }
        for word in WORDS[..] { let _ = names.intern(word.as_bytes(), 0) }
        for word in KNOWN[..] { let _ = names.intern(word.as_bytes(), 0) }
        for cast in CASTS[..] {
            for ty in BOOL + 1..F64 + 1 {
                let word = f"{cast}{names.name(ty)}".to_string()
                let _ = names.intern(word.as_bytes(), 0)
            }
        }
        names
    }

    // Without the names that every table has, to put there while the real one is somewhere else.
    pub fn empty() -> Names {
        Names(slots: List.new(), shift: 0, keys: List.new(), places: List.new(), text: String.new())
    }

    pub fn copied(self) -> Names {
        Names(slots: self.slots.clone(), shift: self.shift, keys: self.keys.clone(), places: self.places.clone(), text: self.text.clone())
    }

    // The number of ids, with that of no name.
    pub fn len(self) -> usize {
        self.places.len()
    }

    pub fn text_len(self, id: u32) -> u32 {
        self.places[checked id.to_usize()].len
    }

    pub fn name(self, id: u32) -> Str {
        let place = self.places[checked id.to_usize()]
        let start = place.start.to_usize()
        self.text.as_str()[checked start..start + place.len.to_usize()]
    }

    // The id of the name at `at`, which goes on as long as there are letters, digits and `_`, and its end.
    pub fn intern(inout self, bytes: Slice[u8], at: usize) -> (u32, usize) {
        let stops = no_name_bits(load(bytes, at))
        let len = stops.trailing_zeros().to_usize()
        // Without a stop the name may go on.
        if stops == 0 || len > 16 {
            return self.intern_long(bytes, at)
        }
        let low = word(bytes, at) & LOW_MASKS[len & 31]
        let high = word(bytes, at + 8) & HIGH_MASKS[len & 31]
        var i = (mix(low, high) >> self.shift).to_usize()
        loop {
            let id = self.slots[checked i]
            let key = self.keys[checked id.to_usize()]
            if key.low == low && key.high == high {
                return (id, at + len)
            }
            if id == NO_NAME {
                return (self.add(bytes, at, len, low, high), at + len)
            }
            i = (i + 1) & (self.slots.len() - 1)
        }
    }

    @cold
    fn intern_long(inout self, bytes: Slice[u8], at: usize) -> (u32, usize) {
        var end = at
        loop {
            let stops = no_name_bits(load(bytes, end))
            if stops != 0 {
                end += stops.trailing_zeros().to_usize()
                break
            }
            end += WIDTH
        }
        // The key is a hash of all of it, so the text is compared too.
        let low = word(bytes, at)
        var high = (end - at).to_u64()
        var from = at + 8
        while from + 8 < end {
            high = mix_all(word(bytes, from), high)
            from += 8
        }
        high = mix_all(word(bytes, end - 8), high) | 1u64 << 63u64
        var i = (mix(low, high) >> self.shift).to_usize()
        loop {
            let id = self.slots[checked i]
            if id == NO_NAME {
                return (self.add(bytes, at, end - at, low, high), end)
            }
            let key = self.keys[checked id.to_usize()]
            if key.low == low && key.high == high && self.name(id).as_bytes() == bytes[checked at..end] {
                return (id, end)
            }
            i = (i + 1) & (self.slots.len() - 1)
        }
    }

    @cold
    fn add(inout self, bytes: Slice[u8], at: usize, len: usize, low: u64, high: u64) -> u32 {
        let id = self.places.len().wrapping_to_u32()
        if (self.places.len() + 1) * 2 > self.slots.len() { self.grow() }
        self.keys.push(Key(low: low, high: high))
        self.put(id)
        self.places.push(Place(start: self.text.byte_len().wrapping_to_u32(), len: len.wrapping_to_u32()))
        // Letters, digits and `_` only.
        unsafe {
            self.text.push_str(Str.from_utf8_unchecked(bytes[checked at..at + len]))
        }
        id
    }

    fn put(inout self, id: u32) {
        let key = self.keys[checked id.to_usize()]
        var i = (mix(key.low, key.high) >> self.shift).to_usize()
        while self.slots[checked i] != NO_NAME { i = (i + 1) & (self.slots.len() - 1) }
        self.slots[checked i] = id
    }

    fn grow(inout self) {
        self.slots = List[u32].filled(self.slots.len() * 2, NO_NAME)
        self.shift -= 1
        for id in 1..self.keys.len() { self.put(id.wrapping_to_u32()) }
    }
}

@test
fn test_names() {
    var names = Names.new()
    assert(names.name(1).as_bytes() == "fn".as_bytes() && names.name(FIRST_ENDING) == "break" && names.name(KEYWORD_COUNT) == "false")
    assert(names.name(SELF) == "self" && names.name(SELF_TYPE) == "Self" && names.name(VECTOR) == "vector" && names.name(REGION_WORD) == "region")
    assert(names.name(LAST_RESERVED) == "macro" && names.name(UNDERSCORE) == "_" && names.name(STR) == "str")
    assert(names.name(MUT) == "mut" && names.name(SENDABLE) == "Sendable" && names.name(SYNC) == "Sync")
    assert(names.name(CONST) == "const" && names.name(BOOL) == "bool" && names.name(F64) == "f64")
    assert(names.name(CHECKED) == "checked" && names.name(MAX) == "max" && names.name(ASSERT) == "assert")
    assert(names.name(ALIGN) == "align" && names.name(COLD) == "cold" && names.name(DERIVE) == "derive" && names.name(EXPORT) == "export")
    assert(names.name(LINK) == "link" && names.name(REFERENCE) == "reference" && names.name(REFERENCE_CASE) == "reference_case")
    assert(names.name(TEST) == "test" && names.name(NOINLINE) == "noinline" && names.name(MAIN) == "main" && names.name(STRUCT) == "struct")
    assert(names.name(STD) == "std" && names.name(CORE) == "core" && names.name(SLICE) == "Slice" && names.name(STR_TYPE) == "Str")
    assert(names.name(NEVER) == "Never" && names.name(F16) == "f16" && names.name(U256) == "u256" && names.name(SOME) == "Some")
    assert(names.name(NONE_VARIANT) == "None" && names.name(OK) == "Ok" && names.name(ERR) == "Err")
    assert(names.name(IO) == "Io" && names.name(RW_LOCK) == "RwLock" && names.name(READ_GUARD) == "RwLockReadGuard" && names.name(WRITE_GUARD) == "RwLockWriteGuard")
    assert(names.name(SECOND_CLASS) == "second_class" && names.name(EQ) == "Eq" && names.name(COPY) == "Copy" && names.name(DROP) == "Drop")
    assert(names.name(CLONE) == "Clone" && names.name(CLONE_METHOD) == "clone" && names.name(SIMD_ELEM) == "SimdElem")
    assert(names.name(ORD) == "Ord" && names.name(DEBUG) == "Debug" && names.name(REM) == "Rem" && names.name(NOT) == "Not" && names.name(NEG) == "Neg")
    assert(names.name(UNSAFE_CELL) == "UnsafeCell" && names.name(REGION_REF) == "region_ref" && names.name(LENT) == "__Lent")
    assert(names.name(OPTION) == "Option" && names.name(LIST) == "List" && names.name(ABORT) == "abort" && names.name(ARGS) == "args")
    assert(names.name(SOA) == "soa" && names.name(BYTES) == "Bytes" && names.name(AS_SLICE) == "as_slice" && names.name(ITER) == "iter" && names.name(PTR_OFFSET_USIZE) == "__ptr_offset_usize")
    assert(names.name(FIRST_CAST) == "to_char" && names.name(FIRST_CAST + CAST_TYPES) == "wrapping_to_char" && names.name(LAST_CAST) == "try_to_f64")
    assert(names.name(ID) == "Id" && names.name(TABLE) == "Table" && names.name(ID_FROM) == "__id_from" && names.name(ENCODE) == "Encode" && names.name(DECODE_VALUES_END) == "__decode_values_end")
    assert(names.name(NULL) == "null" && names.name(OFFSET) == "offset" && names.name(MAP_ADAPTER) == "MapAdapter" && names.name(ITER_COLLECT) == "__iter_collect_list")
    assert(names.name(POSITION) == "position" && names.name(STEP_BY) == "step_by" && names.name(FILTER_MAP_ADAPTER) == "FilterMapAdapter" && names.name(ITER_MAX) == "__iter_max")
    assert(names.name(PUSH_STR) == "push_str" && names.name(HASH_METHOD) == "hash" && names.name(VARIANT_OF) == "__variant_of")
    assert(names.name(TO_STRING) == "to_string" && names.name(LINE_END) == "__line_end" && names.name(FMT_PAD) == "__fmt_pad_in_place" && names.name(SPLIT) == "Split")
    assert(names.name(MEMORY_ALLOC) == "__alloc" && names.name(MEMORY_DEALLOC) == "__dealloc")
    assert(names.name(RC) == "Rc" && names.name(PUSH_HANDLE) == "__push_handle" && names.name(REGION_RESET) == "__reset" && names.name(CHUNKS_MUT) == "chunks_mut" && names.name(COPYABLE) == "Copyable" && names.name(GET_MUT) == "get_mut" && names.name(SPAWN) == "spawn" && names.name(ALLOC) == "alloc")
    assert(names.name(SPLAT) == "splat" && names.name(TO_BITMASK) == "to_bitmask" && names.name(SORT_BY_KEY) == "sort_by_key" && names.name(SOA_GATHER_COL) == "__soa_gather_col" && names.name(USES_CANCEL) == "__uses_cancel" && names.name(PAR_FOR) == "__par_for" && names.name(CELL_GIVE) == "__cell_give" && names.name(MEM_DEALLOC) == "__mem_dealloc" && names.name(OWNS_MEMORY) == "owns_memory" && names.name(MEM_DROP_IN_PLACE) == "__mem_drop_in_place" && names.name(SLICE_FROM_PARTS) == "__slice_from_parts" && names.name(SLICE_MUT_FROM_PARTS) == "__slice_mut_from_parts" && names.name(LIST_INTO_ITER) == "ListIntoIter" && names.name(THREAD_BLOCKS) == "__thread_blocks")
    let text = "a abcdefghijklmnop abcdefghijklmnopq abcdefghijklmnopr abcdefghijklmnopqrstuvwxyz0123456789_ABCDEFG a"
    var at = 0usize
    var ids = List[u32].new()
    while at < text.byte_len() {
        let (id, end) = names.intern(text.as_bytes(), at)
        assert(names.name(id) == text[checked at..end])
        ids.push(id)
        at = end + 1
    }
    assert(ids.len() == 6 && ids[checked 0] == ids[checked 5] && ids[checked 2] != ids[checked 3])
    // Many names, so that the table grows.
    for i in 0..5000 {
        let name = f"name_{i}".to_string()
        let (id, end) = names.intern(name.as_bytes(), 0)
        assert(end == name.byte_len() && names.name(id) == name.as_str())
        assert(names.intern(name.as_bytes(), 0).0 == id)
    }
}
