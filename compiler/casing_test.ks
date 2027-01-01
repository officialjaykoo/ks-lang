// Tests of `check/decl/casing.ks`, and of the names in std: a program does not check those. In the main folder: `ksc test compiler/casing_test.ks`.

use base.names.Names
use check.decl.casing
use check.decl.casing.Style
use check.decl.heads.Sources
use parse.loader
use parse.std_files

@test
fn right_names() {
    for name in ["Point", "HttpServer", "HTTPServer", "X86_64", "Point2d", "_Unused", "Lent_", "T", "_", "__", "A1"][..] { assert(casing.fits(name, Style.Pascal)) }
    for name in ["point", "Http_Server", "HTTP_SERVER", "Point_2d", "_point", "X86__64"][..] { assert(!casing.fits(name, Style.Pascal)) }
    for name in ["read_file", "x", "_x", "__x_1", "type_", "x2", "a_1", "_"][..] { assert(casing.fits(name, Style.Snake)) }
    for name in ["readFile", "X", "read__file", "Read_file"][..] { assert(!casing.fits(name, Style.Snake)) }
    for name in ["MAX", "MAX_LEN", "_MAX", "N", "X2", "A__B"][..] { assert(casing.fits(name, Style.Upper)) }
    for name in ["max", "Max", "MAX_len"][..] { assert(!casing.fits(name, Style.Upper)) }
    assert(casing.fits("T", Style.Letter) && !casing.fits("t", Style.Letter) && !casing.fits("T1", Style.Letter) && !casing.fits("_", Style.Letter))
}

@test
fn new_names() {
    for (name, pascal, snake, upper) in [
        ("read_file", "ReadFile", "read_file", "READ_FILE"), ("readFile", "ReadFile", "read_file", "READ_FILE"), ("HTTPServer", "HttpServer", "http_server", "HTTP_SERVER"),
        ("MAX_LEN", "MaxLen", "max_len", "MAX_LEN"), ("_oldName", "_OldName", "_old_name", "_OLD_NAME"), ("x86_64", "X86_64", "x86_64", "X86_64"), ("a__b", "AB", "a_b", "A_B"),
        ("getX2", "GetX2", "get_x2", "GET_X2"), ("Name_", "Name_", "name_", "NAME_"),
    ][..] {
        assert(casing.cased(name, Style.Pascal).as_str() == pascal && casing.cased(name, Style.Snake).as_str() == snake && casing.cased(name, Style.Upper).as_str() == upper)
        assert(casing.fits(pascal, Style.Pascal) && casing.fits(snake, Style.Snake) && casing.fits(upper, Style.Upper))
    }
}

@test
fn names_of_files() {
    let all = Names.new()
    for name in ["main", "my_app", "x2", "_x", "i64", "type_"][..] { assert(casing.file_name(name, all).is_none()) }
    for (name, new) in [
        ("my-app", "my_app"), ("myApp", "my_app"), ("My-App", "my_app"), ("my--app", "my_app"), ("a.b", "a_b"), ("a b", "a_b"), ("2048", "_2048"), ("loop", "loop_"), ("Const", "const_"),
        ("café", "caf_"), ("시작", "main"), ("", "main"), ("-", "main"),
    ][..] {
        assert(casing.file_name(name, all).unwrap().as_str() == new)
        assert(casing.file_name(new, all).is_none())
    }
}

@test
fn names_of_std() {
    let io = BlockingIo.new()
    for system in ["windows", "linux"][..] {
        var all = Names.new()
        let std = std_files.load(io, "std", system, &all)
        let program = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
        let wrong = casing.of_std(Sources(std: std, program: program), all)
        for text in wrong { io.println(text.as_str()) }
        assert(wrong.is_empty())
    }
}
