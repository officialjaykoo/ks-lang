# Formatting and editor support

`ksc fmt` and `ksc lsp`.

`ksc fmt` formats KS source files in one fixed style with no configuration options. The author keeps line breaks; indentation is 4 spaces per level, spacing around operators and brackets is normalized, and comments and strings stay verbatim. Before writing any file, `ksc fmt` re-lexes and re-parses the result to verify that the tokens, comments, and syntax tree are unchanged.

```text
ksc fmt                    # format every .ks file in the nearest ks.toml package
ksc fmt src/main.ks        # format given files or directories
ksc fmt --check            # exit 1 if any file would change
ksc fmt --stdin            # format stdin to stdout
```

`ksc lsp` runs an LSP 3.17 language server over stdin and stdout for editors such as VS Code (`editors/vscode`). It provides live `ksc check` diagnostics (including proofs and allocation hints), quick fixes, formatting, hover, go-to-definition (including `std`), find references, package-wide rename, document and workspace symbols, completion, and signature help.

In VS Code, enable `"editor.formatOnSave": true` to format `.ks` files on save.

```ks
fn add(a: i64, b: i64) -> i64 {
    a + b
}

fn main() {
    assert(add(2, 3) == 5)
}
```

<!-- also: fmt, lsp, formatter, language server, vscode, editor -->
