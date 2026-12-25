//! Regression tests for Chunk 4 code review:
//! `Rc` / `Arc` / `Region` / `Pool` + `unsafe` / FFI.

use std::path::PathBuf;
use std::process::Command;

fn compile_binary(tag: &str, src: &str, extra_args: &[&str]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_hu_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let mut args = vec![
        "build",
        ks_file.to_str().unwrap(),
        "-o",
        exe_file.to_str().unwrap(),
    ];
    args.extend_from_slice(extra_args);

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(&args)
        .output()
        .expect("run ksc build");
    assert!(
        out.status.success(),
        "ksc build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe_file
}

fn run_ok(tag: &str, src: &str, extra_args: &[&str]) {
    let exe = compile_binary(tag, src, extra_args);
    let out = Command::new(&exe).output().expect("run binary");
    assert!(
        out.status.success(),
        "{tag} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn run_expect_abort(tag: &str, src: &str) {
    let exe = compile_binary(tag, src, &[]);
    let out = Command::new(&exe).output().expect("run binary");
    assert!(
        !out.status.success(),
        "expected `{tag}` to abort, but it exited with {:?}\nstdout:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout)
    );
}

fn expect_compile_err(tag: &str, src: &str, needle: &str) {
    let ast = ks_syntax::parse(src).unwrap_or_else(|e| panic!("parse {tag}: {e:?}"));
    let err = ks_sema::check_module(&ast)
        .expect_err(&format!("expected compile error for `{tag}`, but sema succeeded"));
    assert!(
        err.message.contains(needle) || err.code == needle,
        "{tag}: expected error containing `{needle}`, got [{}] {}",
        err.code,
        err.message
    );
}

#[test]
fn rc_pool_regionbox_lock_receiver_during_closure() {
    expect_compile_err(
        "rc_get_mut_capture_self",
        r#"
use std.rc.Rc
fn main() {
    var rc = Rc.new(String.from_str("hello"))
    let _ = rc.get_mut(fn[&rc](inout s) {
        rc = Rc.new(String.from_str("bye"))
        s.push_str("!")
    })
}
"#,
        "exclusivity violation",
    );

    expect_compile_err(
        "pool_with_mut_capture_self",
        r#"
use std.mem.Pool
fn main() {
    var pool = Pool[i64].new()
    let h = pool.insert(10)
    let _ = pool.with_mut(h, fn[&pool](inout x) {
        let _ = pool.remove(h)
        x = 99
    })
}
"#,
        "exclusivity violation",
    );

    expect_compile_err(
        "regionbox_with_mut_capture_self",
        r#"
fn main() {
    region r {
        var rb = r.alloc(10)
        rb.with_mut(fn[&rb](inout x) {
            rb.set(20)
            x = 30
        })
    }
}
"#,
        "exclusivity violation",
    );
}

#[test]
fn unsafe_fn_cannot_be_used_as_safe_fn_value() {
    expect_compile_err(
        "unsafe_fn_as_value",
        r#"
unsafe fn deref_raw(p: *i64) -> i64 {
    p.read()
}

fn main() {
    let f = deref_raw
    let _ = f(Ptr[i64].null())
}
"#,
        "unsafe operation",
    );
}

#[test]
fn raw_ptr_write_moves_non_copy_without_double_free() {
    expect_compile_err(
        "ptr_write_requires_move",
        r#"
fn main() {
    var dst = String.from_str("old")
    let src = String.from_str("new")
    unsafe {
        ptr_of(&dst).write(src)
    }
}
"#,
        "move",
    );

    let ok_src = r#"
fn swap_str() {
    var dst = String.from_str("old_value")
    let src = String.from_str("new_value")
    let p = ptr_of(&dst)
    let old = unsafe {
        let prev = p.read()
        p.write(move src)
        prev
    }
    assert(old.as_str() == "old_value")
    assert(dst.as_str() == "new_value")
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    swap_str()
    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("ptr_write_move_balanced", ok_src, &["--count-allocs"]);
}

#[test]
fn region_zst_valid_id_and_overflow_invalid_id_abort() {
    // Allocating a ZST on a fresh Region must produce a valid (non-null) RegionId.
    let zst_src = r#"
fn main() {
    region r {
        let e: Array[u8, 0] = Array.filled(0u8)
        let id = r.alloc_id(move e)
        assert(id.is_valid())
    }
}
"#;
    run_ok("region_zst_id", zst_src, &[]);

    // Multiplication overflow in `Region.alloc_slice` must abort instead of wrapping.
    let overflow_src = r#"
fn main() {
    let args = BlockingIo.new().args()
    let z = args.len() - args.len()
    let huge = (z - 1usize) / 8usize + 1usize
    region r {
        let _ = r.alloc_slice(huge, 0i64)
    }
}
"#;
    run_expect_abort("region_slice_overflow", overflow_src);

    // Reading an invalid `RegionId` must abort cleanly instead of dereferencing null.
    let invalid_id_src = r#"
use std.mem.RegionId
fn main() {
    region r {
        let bad: RegionId[i64] = RegionId[i64].invalid()
        let v = r.get(bad)
        assert(v == 0)
    }
}
"#;
    run_expect_abort("region_invalid_id", invalid_id_src);
}
