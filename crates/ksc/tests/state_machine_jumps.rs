use std::process::Command;

fn ksc_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ksc")
}

#[test]
fn direct_state_machine_jumps_enum_and_int_emit_direct_mir_and_run_correctly() {
    let tmp = std::env::temp_dir().join("ks_test_state_machine_jumps");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let src = r#"
enum State {
    Start,
    InWord,
    InNum,
    Done,
}

fn scan_enum(s: Str) -> i64 {
    let bytes = s.as_bytes()
    let n = bytes.len()
    var i: usize = 0usize
    var state = State.Start
    var words: i64 = 0
    var nums: i64 = 0
    loop {
        match state {
            State.Start => {
                if i >= n {
                    state = State.Done
                    continue
                }
                let c = bytes[i]
                if c >= 97u8 && c <= 122u8 {
                    words += 1
                    i += 1usize
                    state = State.InWord
                } else if c >= 48u8 && c <= 57u8 {
                    nums += 1
                    i += 1usize
                    state = State.InNum
                } else {
                    i += 1usize
                    state = State.Start
                }
            }
            State.InWord => {
                if i >= n {
                    state = State.Done
                } else {
                    let c = bytes[i]
                    if c >= 97u8 && c <= 122u8 {
                        i += 1usize
                        state = State.InWord
                    } else {
                        state = State.Start
                    }
                }
            }
            State.InNum => {
                if i >= n {
                    state = State.Done
                } else {
                    let c = bytes[i]
                    if c >= 48u8 && c <= 57u8 {
                        i += 1usize
                        state = State.InNum
                    } else {
                        state = State.Start
                    }
                }
            }
            State.Done => {
                break
            }
        }
    }
    words * 100 + nums
}

fn scan_int(n: i64) -> i64 {
    var state: i64 = 0
    var i: i64 = 0
    var acc: i64 = 0
    loop {
        match state {
            0 => {
                if i >= n {
                    state = 2
                    continue
                }
                acc += 1
                i += 1
                state = 1
            }
            1 => {
                if i >= n {
                    state = 2
                    continue
                }
                acc += 10
                i += 1
                state = 0
            }
            _ => {
                break
            }
        }
    }
    acc
}

fn main() {
    let a = scan_enum("abc 123 def 4567 ghi")
    let b = scan_int(6)
    assert(a == 302)
    assert(b == 33)
}
"#;

    let ks_path = tmp.join("sm.ks");
    let exe_path = tmp.join("sm.exe");
    std::fs::write(&ks_path, src).unwrap();

    // 1. Check MIR output verifies direct jumps (no `goto -> bb_hdr` from arm transitions).
    let chk = Command::new(ksc_bin())
        .args(["check", ks_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run ksc check --emit-mir");
    assert!(
        chk.status.success(),
        "ksc check failed: {}",
        String::from_utf8_lossy(&chk.stderr)
    );
    let mir_txt = String::from_utf8_lossy(&chk.stdout);
    for fn_name in ["scan_enum", "scan_int"] {
        let fn_mir = mir_txt
            .split(&format!("fn {fn_name}("))
            .nth(1)
            .unwrap_or_else(|| panic!("{fn_name} missing in MIR"))
            .split("\nfn ")
            .next()
            .unwrap();
        let mut hdr_bb: Option<String> = None;
        let mut cur_bb = String::new();
        for line in fn_mir.lines() {
            let t = line.trim();
            if t.starts_with("bb") && t.ends_with(':') {
                cur_bb = t.trim_end_matches(':').to_string();
            } else if hdr_bb.is_none() && t.starts_with("switchInt(") {
                hdr_bb = Some(cur_bb.clone());
            }
        }
        let hdr_bb = hdr_bb.unwrap_or_else(|| panic!("dispatch switchInt header in {fn_name}"));
        let goto_hdr = format!("goto -> {hdr_bb};");
        let backedge_count = fn_mir.matches(&goto_hdr).count();
        assert_eq!(
            backedge_count, 0,
            "expected 0 `goto -> {hdr_bb};` edges in `{fn_name}` (entry and all arm transitions should jump directly), got {backedge_count} in:\n{fn_mir}"
        );
    }

    // 2. Build and run native binary to verify runtime correctness.
    let build = Command::new(ksc_bin())
        .args(["build", ks_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .expect("run ksc build");
    assert!(
        build.status.success(),
        "ksc build failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run sm.exe");
    assert!(
        run.status.success(),
        "sm.exe failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
