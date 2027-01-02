# Formatting and editor support

`pado fmt` and `pado lsp`.

`pado fmt` formats Pado source files in one fixed style with no configuration options. The author keeps line breaks; indentation is 4 spaces per level, spacing around operators and brackets is normalized, and comments and strings stay verbatim. Before writing any file, `pado fmt` re-lexes and re-parses the result to verify that the tokens, comments, and syntax tree are unchanged.

```text
pado fmt                    # format every .pa file in the nearest pado.toml package
pado fmt src/main.pa        # format given files or directories
pado fmt --check            # exit 1 if any file would change
pado fmt --stdin            # format stdin to stdout
```

`pado lsp` runs an LSP 3.17 language server over stdin and stdout for editors such as VS Code (`editors/vscode`). It provides live `pado check` diagnostics (including proofs and allocation hints), quick fixes, formatting, hover, go-to-definition (including `std`), find references, package-wide rename, document and workspace symbols, completion, and signature help.

In VS Code, enable `"editor.formatOnSave": true` to format `.pa` files on save.

```pado
fn add(a: i64, b: i64) -> i64 {
    a + b
}

fn main() {
    assert(add(2, 3) == 5)
}
```

<!-- also: fmt, lsp, formatter, language server, vscode -->
