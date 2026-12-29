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

/// A chain of tests that LLVM would cut into several switches is one switch.
#[test]
fn a_match_with_many_arms_is_one_switch() {
    let tmp = std::env::temp_dir().join("ks_test_many_arms");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let lines = |f: &dyn Fn(usize) -> String| (0..150).map(f).collect::<Vec<_>>().join("\n");
    let ints = lines(&|i| format!("            {i} => {{ sum = sum * 3 + {} }}", i * 7 + 1));
    let variants = lines(&|i| format!("    V{i},"));
    let enums = lines(&|i| format!("        Op.V{i} => {}", i * 5 + 2));
    let few = (0..20).map(|i| format!("        {i} => {}", i * i)).collect::<Vec<_>>().join("\n");
    let src = format!(
        r#"
type Ins {{ op: i64, arg: i64 }}

enum Op {{
{variants}
}}

fn ints(code: Slice[Ins]) -> i64 {{
    var pc = 0usize
    var sum = 0
    while pc < code.len() {{
        match code[pc].op {{
{ints}
            _ => {{ sum += code[pc].arg }}
        }}
        pc += 1
    }}
    sum
}}

fn enums(op: Op) -> i64 {{
    match op {{
{enums}
    }}
}}

fn few(n: i64) -> i64 {{
    match n {{
{few}
        _ => -1
    }}
}}

fn main() {{
    let io = BlockingIo.new()
    var code = List[Ins].new()
    for op in [0, 7, 63, 64, 65, 149, 150, -1][..] {{
        code.push(Ins(op: op, arg: 1000))
    }}
    io.println(f"{{ints(code[..])}} {{enums(Op.V0)}} {{enums(Op.V64)}} {{enums(Op.V149)}} {{few(19)}} {{few(20)}}")
}}
"#
    );
    let ks = tmp.join("many.ks");
    std::fs::write(&ks, src).unwrap();

    let mir = Command::new(ksc_bin()).args(["check", ks.to_str().unwrap(), "--emit-mir"]).output().unwrap();
    assert!(mir.status.success(), "{}", String::from_utf8_lossy(&mir.stderr));
    let mir = String::from_utf8_lossy(&mir.stdout);
    let largest = |name: &str| {
        let body = mir.split(&format!("fn {name}(")).nth(1).unwrap().split("\nfn ").next().unwrap();
        body.lines().filter(|l| l.contains("switchInt(")).map(|l| l.matches(": bb").count() - 1).max().unwrap()
    };
    assert_eq!(largest("ints"), 150);
    assert!(largest("enums") >= 149, "{}", largest("enums"));
    // The compiler in Rust leaves this one to LLVM, and the one in KS makes one switch of each `match`.
    assert!([1, 20].contains(&largest("few")), "{}", largest("few"));

    let run = Command::new(ksc_bin()).args(["run", ks.to_str().unwrap()]).output().unwrap();
    let ops = [0i64, 7, 63, 64, 65, 149];
    let sum = ops.iter().fold(0i64, |sum, op| sum * 3 + op * 7 + 1) + 2000;
    let want = format!("{sum} 2 322 747 361 -1");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), want, "{}", String::from_utf8_lossy(&run.stderr));
}
