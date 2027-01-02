"use strict";

const vscode = require("vscode");
const { execFile, spawn } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

/**
 * Converts a UTF-8 byte offset within `text` into a UTF-16 code unit offset.
 * Used by the `Pado: Why slow` command, whose JSON output uses UTF-8 byte columns.
 */
function utf8ByteOffsetToUtf16(text, byteOffset) {
  if (!byteOffset || byteOffset <= 0) {
    return 0;
  }
  let bytes = 0;
  let i = 0;
  while (i < text.length && bytes < byteOffset) {
    const cp = text.codePointAt(i);
    const utf8Len = cp <= 0x7f ? 1 : cp <= 0x7ff ? 2 : cp <= 0xffff ? 3 : 4;
    const utf16Len = cp > 0xffff ? 2 : 1;
    bytes += utf8Len;
    i += utf16Len;
  }
  return i;
}

function getConfig() {
  const cfg = vscode.workspace.getConfiguration("pado");
  const padoPath = cfg.get("padoPath", "pado") || "pado";
  const libPaths = cfg.get("libPaths", []);
  const libArgs = [];
  if (Array.isArray(libPaths)) {
    for (const dir of libPaths) {
      if (typeof dir === "string" && dir.trim().length > 0) {
        libArgs.push("-L", dir);
      }
    }
  }
  const inspected = cfg.inspect("mingwPath");
  const hasExplicit =
    inspected &&
    (inspected.globalValue !== undefined ||
      inspected.workspaceValue !== undefined ||
      inspected.workspaceFolderValue !== undefined);
  const mingwPath = hasExplicit
    ? String(cfg.get("mingwPath") || "").trim()
    : process.platform === "win32"
      ? "C:\\msys64\\mingw64"
      : "";
  return { padoPath, libArgs, mingwPath };
}

function buildExecOptions(mingwPath) {
  const env = { ...process.env };
  if (mingwPath) {
    const binDir = path.join(mingwPath, "bin");
    const pathKey = Object.keys(env).find((k) => k.toLowerCase() === "path") || "PATH";
    env[pathKey] = env[pathKey] ? `${binDir}${path.delimiter}${env[pathKey]}` : binDir;
  }
  return { windowsHide: true, maxBuffer: 10 * 1024 * 1024, env };
}

function isSpawnError(err) {
  return Boolean(err && typeof err.code === "string");
}

function toLspPos(pos) {
  return { line: pos.line, character: pos.character };
}

function toLspRange(range) {
  return { start: toLspPos(range.start), end: toLspPos(range.end) };
}

function fromLspPos(p) {
  if (!p) return new vscode.Position(0, 0);
  return new vscode.Position(Math.max(0, p.line || 0), Math.max(0, p.character || 0));
}

function fromLspRange(r) {
  if (!r) return new vscode.Range(0, 0, 0, 0);
  return new vscode.Range(fromLspPos(r.start), fromLspPos(r.end));
}

function fromLspSeverity(sev) {
  switch (sev) {
    case 1: return vscode.DiagnosticSeverity.Error;
    case 2: return vscode.DiagnosticSeverity.Warning;
    case 3: return vscode.DiagnosticSeverity.Information;
    case 4: return vscode.DiagnosticSeverity.Hint;
    default: return vscode.DiagnosticSeverity.Error;
  }
}

function fromLspSymbolKind(k) {
  // LSP SymbolKind (1-based) maps directly to VS Code SymbolKind (0-based).
  if (typeof k === "number" && k >= 1 && k <= 26) {
    return k - 1;
  }
  return vscode.SymbolKind.Variable;
}

function fromLspCompletionKind(k) {
  if (typeof k === "number" && k >= 1 && k <= 25) {
    return k - 1;
  }
  return vscode.CompletionItemKind.Text;
}

function fromLspDocSymbol(sym) {
  const ds = new vscode.DocumentSymbol(
    sym.name || "",
    sym.detail || "",
    fromLspSymbolKind(sym.kind),
    fromLspRange(sym.range),
    fromLspRange(sym.selectionRange || sym.range)
  );
  if (Array.isArray(sym.children)) {
    ds.children = sym.children.map(fromLspDocSymbol);
  }
  return ds;
}

function fromLspWorkspaceEdit(edit) {
  const wsEdit = new vscode.WorkspaceEdit();
  if (edit && edit.changes && typeof edit.changes === "object") {
    for (const [uriStr, edits] of Object.entries(edit.changes)) {
      if (!Array.isArray(edits)) continue;
      const uri = vscode.Uri.parse(uriStr);
      for (const e of edits) {
        wsEdit.replace(uri, fromLspRange(e.range), typeof e.newText === "string" ? e.newText : "");
      }
    }
  }
  return wsEdit;
}

/**
 * Minimal zero-dependency LSP 3.17 client over Content-Length framed stdio.
 */
class PadoLspClient {
  constructor(diagCollection, onSpawnError) {
    this.diagCollection = diagCollection;
    this.onSpawnError = onSpawnError;
    this.proc = null;
    this.nextId = 1;
    this.pending = new Map();
    this.buffer = Buffer.alloc(0);
    this.ready = false;
    this.stopping = false;
    this.restartTimes = [];
    this.notifiedCrashLimit = false;
    this.openDocs = new Map();
  }

  start() {
    if (this.proc || this.stopping) {
      return;
    }
    const { padoPath, mingwPath } = getConfig();
    const opts = buildExecOptions(mingwPath);
    let proc;
    try {
      proc = spawn(padoPath, ["lsp"], { stdio: ["pipe", "pipe", "pipe"], windowsHide: true, env: opts.env });
    } catch (err) {
      this.onSpawnError(padoPath, err);
      return;
    }
    this.proc = proc;
    this.buffer = Buffer.alloc(0);
    this.ready = false;

    if (proc.stdin) {
      proc.stdin.on("error", () => {});
    }
    if (proc.stderr) {
      proc.stderr.on("data", () => {});
      proc.stderr.on("error", () => {});
    }

    proc.on("error", (err) => {
      if (this.proc === proc) {
        this.proc = null;
        this.ready = false;
      }
      this.rejectAll(err);
      this.onSpawnError(padoPath, err);
    });

    proc.stdout.on("data", (chunk) => this.onData(chunk));

    proc.on("exit", () => {
      if (this.proc !== proc) {
        return;
      }
      this.proc = null;
      this.ready = false;
      this.rejectAll(new Error("pado lsp exited"));
      if (this.stopping) {
        return;
      }
      const now = Date.now();
      const windowMs = 3 * 60 * 1000;
      this.restartTimes = this.restartTimes.filter((t) => now - t < windowMs);
      this.restartTimes.push(now);
      if (this.restartTimes.length > 5) {
        if (!this.notifiedCrashLimit) {
          this.notifiedCrashLimit = true;
          vscode.window.showWarningMessage(
            "Pado: pado lsp stopped more than 5 times in 3 minutes and will not be restarted automatically."
          );
        }
        return;
      }
      setTimeout(() => {
        if (!this.stopping && !this.proc) {
          this.start();
        }
      }, 300);
    });

    this.initialize();
  }

  async initialize() {
    const folders = vscode.workspace.workspaceFolders;
    const rootUri = folders && folders.length > 0 ? folders[0].uri.toString() : null;
    try {
      await this.sendRequest("initialize", {
        processId: process.pid,
        rootUri,
        capabilities: {
          general: { positionEncodings: ["utf-16"] },
          textDocument: {
            synchronization: { didSave: true },
            hover: { contentFormat: ["markdown", "plaintext"] },
            completion: { completionItem: { documentationFormat: ["markdown", "plaintext"] } },
            signatureHelp: { signatureInformation: { documentationFormat: ["markdown", "plaintext"] } },
            documentSymbol: { hierarchicalDocumentSymbolSupport: true },
            rename: { prepareSupport: true },
          },
        },
      });
      this.sendNotification("initialized", {});
      this.ready = true;
      for (const doc of this.openDocs.values()) {
        this.didOpen(doc, true);
      }
    } catch {
      // Handled by exit/error listener.
    }
  }

  restart() {
    this.restartTimes = [];
    this.notifiedCrashLimit = false;
    this.stop().then(() => {
      this.stopping = false;
      this.start();
    });
  }

  async stop() {
    this.stopping = true;
    const proc = this.proc;
    this.proc = null;
    this.ready = false;
    if (!proc) {
      return;
    }
    try {
      this.sendRaw(proc, { jsonrpc: "2.0", id: this.nextId++, method: "shutdown", params: null });
      this.sendRaw(proc, { jsonrpc: "2.0", method: "exit", params: null });
    } catch {}
    this.rejectAll(new Error("pado lsp stopped"));
    setTimeout(() => {
      try {
        proc.kill();
      } catch {}
    }, 300);
  }

  rejectAll(err) {
    for (const entry of this.pending.values()) {
      entry.reject(err);
    }
    this.pending.clear();
  }

  sendRaw(proc, obj) {
    if (!proc || !proc.stdin || proc.stdin.destroyed) {
      return;
    }
    const body = Buffer.from(JSON.stringify(obj), "utf8");
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "ascii");
    try {
      proc.stdin.write(Buffer.concat([header, body]));
    } catch {}
  }

  sendNotification(method, params) {
    if (!this.proc) return;
    this.sendRaw(this.proc, { jsonrpc: "2.0", method, params });
  }

  sendRequest(method, params, token) {
    if (!this.proc) {
      return Promise.reject(new Error("pado lsp is not running"));
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      if (token && token.onCancellationRequested) {
        token.onCancellationRequested(() => {
          if (this.pending.has(id)) {
            this.sendNotification("$/cancelRequest", { id });
          }
        });
      }
      this.sendRaw(this.proc, { jsonrpc: "2.0", id, method, params });
    });
  }

  onData(chunk) {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    while (true) {
      const headerEnd = this.buffer.indexOf("\r\n\r\n");
      if (headerEnd === -1) {
        return;
      }
      const headerStr = this.buffer.slice(0, headerEnd).toString("ascii");
      const match = /content-length:\s*(\d+)/i.exec(headerStr);
      if (!match) {
        this.buffer = this.buffer.slice(headerEnd + 4);
        continue;
      }
      const len = parseInt(match[1], 10);
      const total = headerEnd + 4 + len;
      if (this.buffer.length < total) {
        return;
      }
      const bodyStr = this.buffer.slice(headerEnd + 4, total).toString("utf8");
      this.buffer = this.buffer.slice(total);
      let msg;
      try {
        msg = JSON.parse(bodyStr);
      } catch {
        continue;
      }
      this.handleMessage(msg);
    }
  }

  handleMessage(msg) {
    if (msg && msg.id !== undefined && msg.method === undefined) {
      const entry = this.pending.get(msg.id);
      if (entry) {
        this.pending.delete(msg.id);
        if (msg.error) {
          const err = new Error(msg.error.message || "LSP error");
          err.code = msg.error.code;
          entry.reject(err);
        } else {
          entry.resolve(msg.result);
        }
      }
      return;
    }
    if (msg && msg.method === "textDocument/publishDiagnostics" && msg.params) {
      const uri = vscode.Uri.parse(msg.params.uri);
      const list = Array.isArray(msg.params.diagnostics) ? msg.params.diagnostics : [];
      const diags = list.map((d) => {
        const diag = new vscode.Diagnostic(
          fromLspRange(d.range),
          d.message || "",
          fromLspSeverity(d.severity)
        );
        diag.source = d.source || "pado";
        if (d.code !== undefined) {
          diag.code = d.code;
        }
        return diag;
      });
      this.diagCollection.set(uri, diags);
    }
  }

  didOpen(doc, forceSend) {
    if (!doc || doc.languageId !== "pado" || doc.uri.scheme !== "file") return;
    const key = doc.uri.toString();
    this.openDocs.set(key, doc);
    if (!this.ready && !forceSend) return;
    this.sendNotification("textDocument/didOpen", {
      textDocument: {
        uri: key,
        languageId: "pado",
        version: doc.version,
        text: doc.getText(),
      },
    });
  }

  didChange(event) {
    const doc = event.document;
    if (!doc || doc.languageId !== "pado" || doc.uri.scheme !== "file") return;
    const key = doc.uri.toString();
    this.openDocs.set(key, doc);
    if (!this.ready || event.contentChanges.length === 0) return;
    const changes = event.contentChanges.map((ch) => ({
      range: toLspRange(ch.range),
      text: ch.text,
    }));
    this.sendNotification("textDocument/didChange", {
      textDocument: { uri: key, version: doc.version },
      contentChanges: changes,
    });
  }

  didSave(doc) {
    if (!doc || doc.languageId !== "pado" || doc.uri.scheme !== "file") return;
    if (!this.ready) return;
    this.sendNotification("textDocument/didSave", {
      textDocument: { uri: doc.uri.toString() },
    });
  }

  didClose(doc) {
    if (!doc || doc.languageId !== "pado" || doc.uri.scheme !== "file") return;
    const key = doc.uri.toString();
    this.openDocs.delete(key);
    if (!this.ready) return;
    this.sendNotification("textDocument/didClose", {
      textDocument: { uri: key },
    });
  }
}

let activeClient = null;

function activate(context) {
  const diagCollection = vscode.languages.createDiagnosticCollection("pado");
  const whySlowCollection = vscode.languages.createDiagnosticCollection("pado-why-slow");
  context.subscriptions.push(diagCollection, whySlowCollection);

  let warnedMissingPado = false;
  function warnPadoOnce(padoPath, err) {
    if (warnedMissingPado) {
      return;
    }
    warnedMissingPado = true;
    const detail = err && err.code === "ENOENT"
      ? `Could not find "${padoPath}". Set "pado.padoPath" in VS Code settings or add pado to PATH.`
      : `Failed to start "${padoPath}": ${err ? err.message : "unknown error"}`;
    vscode.window.showWarningMessage(`Pado: ${detail}`);
  }

  const client = new PadoLspClient(diagCollection, warnPadoOnce);
  activeClient = client;
  client.start();

  const selector = { language: "pado", scheme: "file" };

  // Hover
  context.subscriptions.push(
    vscode.languages.registerHoverProvider(selector, {
      async provideHover(doc, pos, token) {
        if (!client.ready) return null;
        try {
          const res = await client.sendRequest(
            "textDocument/hover",
            { textDocument: { uri: doc.uri.toString() }, position: toLspPos(pos) },
            token
          );
          if (!res || !res.contents) return null;
          const val = typeof res.contents === "string" ? res.contents : res.contents.value || "";
          const md = new vscode.MarkdownString(val);
          return new vscode.Hover(md, res.range ? fromLspRange(res.range) : undefined);
        } catch {
          return null;
        }
      },
    })
  );

  // Definition
  context.subscriptions.push(
    vscode.languages.registerDefinitionProvider(selector, {
      async provideDefinition(doc, pos, token) {
        if (!client.ready) return null;
        try {
          const res = await client.sendRequest(
            "textDocument/definition",
            { textDocument: { uri: doc.uri.toString() }, position: toLspPos(pos) },
            token
          );
          if (!res) return null;
          const locs = Array.isArray(res) ? res : [res];
          return locs
            .filter((l) => l && l.uri)
            .map((l) => new vscode.Location(vscode.Uri.parse(l.uri), fromLspRange(l.range)));
        } catch {
          return null;
        }
      },
    })
  );

  // References
  context.subscriptions.push(
    vscode.languages.registerReferenceProvider(selector, {
      async provideReferences(doc, pos, ctx, token) {
        if (!client.ready) return [];
        try {
          const res = await client.sendRequest(
            "textDocument/references",
            {
              textDocument: { uri: doc.uri.toString() },
              position: toLspPos(pos),
              context: { includeDeclaration: Boolean(ctx && ctx.includeDeclaration) },
            },
            token
          );
          if (!Array.isArray(res)) return [];
          return res
            .filter((l) => l && l.uri)
            .map((l) => new vscode.Location(vscode.Uri.parse(l.uri), fromLspRange(l.range)));
        } catch {
          return [];
        }
      },
    })
  );

  // Rename + PrepareRename
  context.subscriptions.push(
    vscode.languages.registerRenameProvider(selector, {
      async prepareRename(doc, pos, token) {
        if (!client.ready) throw new Error("Pado language server is not ready.");
        const res = await client.sendRequest(
          "textDocument/prepareRename",
          { textDocument: { uri: doc.uri.toString() }, position: toLspPos(pos) },
          token
        );
        if (!res || !res.range) {
          throw new Error("Cannot rename this symbol.");
        }
        return { range: fromLspRange(res.range), placeholder: res.placeholder || "" };
      },
      async provideRenameEdits(doc, pos, newName, token) {
        if (!client.ready) return null;
        const res = await client.sendRequest(
          "textDocument/rename",
          { textDocument: { uri: doc.uri.toString() }, position: toLspPos(pos), newName },
          token
        );
        if (!res) return null;
        return fromLspWorkspaceEdit(res);
      },
    })
  );

  // Document symbols
  context.subscriptions.push(
    vscode.languages.registerDocumentSymbolProvider(selector, {
      async provideDocumentSymbols(doc, token) {
        if (!client.ready) return [];
        try {
          const res = await client.sendRequest(
            "textDocument/documentSymbol",
            { textDocument: { uri: doc.uri.toString() } },
            token
          );
          if (!Array.isArray(res)) return [];
          return res.map(fromLspDocSymbol);
        } catch {
          return [];
        }
      },
    })
  );

  // Workspace symbols
  context.subscriptions.push(
    vscode.languages.registerWorkspaceSymbolProvider({
      async provideWorkspaceSymbols(query, token) {
        if (!client.ready) return [];
        try {
          const res = await client.sendRequest("workspace/symbol", { query: query || "" }, token);
          if (!Array.isArray(res)) return [];
          return res
            .filter((s) => s && s.location && s.location.uri)
            .map(
              (s) =>
                new vscode.SymbolInformation(
                  s.name || "",
                  fromLspSymbolKind(s.kind),
                  s.containerName || "",
                  new vscode.Location(vscode.Uri.parse(s.location.uri), fromLspRange(s.location.range))
                )
            );
        } catch {
          return [];
        }
      },
    })
  );

  // Completion
  context.subscriptions.push(
    vscode.languages.registerCompletionItemProvider(
      selector,
      {
        async provideCompletionItems(doc, pos, token) {
          if (!client.ready) return [];
          try {
            const res = await client.sendRequest(
              "textDocument/completion",
              { textDocument: { uri: doc.uri.toString() }, position: toLspPos(pos) },
              token
            );
            const items = Array.isArray(res) ? res : res && Array.isArray(res.items) ? res.items : [];
            return items.map((it) => {
              const ci = new vscode.CompletionItem(it.label || "", fromLspCompletionKind(it.kind));
              if (it.detail) ci.detail = it.detail;
              if (it.documentation) {
                const dv = typeof it.documentation === "string" ? it.documentation : it.documentation.value || "";
                ci.documentation = new vscode.MarkdownString(dv);
              }
              return ci;
            });
          } catch {
            return [];
          }
        },
      },
      "."
    )
  );

  // Signature help
  context.subscriptions.push(
    vscode.languages.registerSignatureHelpProvider(
      selector,
      {
        async provideSignatureHelp(doc, pos, token) {
          if (!client.ready) return null;
          try {
            const res = await client.sendRequest(
              "textDocument/signatureHelp",
              { textDocument: { uri: doc.uri.toString() }, position: toLspPos(pos) },
              token
            );
            if (!res || !Array.isArray(res.signatures) || res.signatures.length === 0) return null;
            const sh = new vscode.SignatureHelp();
            sh.activeSignature = res.activeSignature || 0;
            sh.activeParameter = res.activeParameter || 0;
            sh.signatures = res.signatures.map((s) => {
              const si = new vscode.SignatureInformation(s.label || "");
              if (s.documentation) {
                const dv = typeof s.documentation === "string" ? s.documentation : s.documentation.value || "";
                si.documentation = new vscode.MarkdownString(dv);
              }
              if (Array.isArray(s.parameters)) {
                si.parameters = s.parameters.map((p) => new vscode.ParameterInformation(p.label || ""));
              }
              return si;
            });
            return sh;
          } catch {
            return null;
          }
        },
      },
      "(",
      ","
    )
  );

  // Code actions (quick fixes)
  context.subscriptions.push(
    vscode.languages.registerCodeActionsProvider(
      selector,
      {
        async provideCodeActions(doc, range, _ctx, token) {
          if (!client.ready) return [];
          try {
            const res = await client.sendRequest(
              "textDocument/codeAction",
              {
                textDocument: { uri: doc.uri.toString() },
                range: toLspRange(range),
                context: { diagnostics: [] },
              },
              token
            );
            if (!Array.isArray(res)) return [];
            return res.map((a) => {
              const action = new vscode.CodeAction(a.title || "Apply Pado fix", vscode.CodeActionKind.QuickFix);
              if (a.isPreferred) action.isPreferred = true;
              if (a.edit) action.edit = fromLspWorkspaceEdit(a.edit);
              return action;
            });
          } catch {
            return [];
          }
        },
      },
      { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] }
    )
  );

  // Formatting (supports VS Code's built-in `editor.formatOnSave` automatically)
  context.subscriptions.push(
    vscode.languages.registerDocumentFormattingEditProvider(selector, {
      async provideDocumentFormattingEdits(doc, options, token) {
        if (!client.ready) return [];
        try {
          const res = await client.sendRequest(
            "textDocument/formatting",
            {
              textDocument: { uri: doc.uri.toString() },
              options: {
                tabSize: options.tabSize || 4,
                insertSpaces: options.insertSpaces !== false,
              },
            },
            token
          );
          if (!Array.isArray(res)) return [];
          return res.map((e) => vscode.TextEdit.replace(fromLspRange(e.range), e.newText || ""));
        } catch {
          return [];
        }
      },
    })
  );

  // Command: Pado: Fix file
  context.subscriptions.push(
    vscode.commands.registerCommand("pado.fixFile", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor || editor.document.languageId !== "pado" || editor.document.uri.scheme !== "file") {
        vscode.window.showInformationMessage("Pado: Open a .pa file to run Pado: Fix file.");
        return;
      }
      const doc = editor.document;
      const targetUri = doc.uri;
      if (doc.isDirty) {
        const saved = await doc.save();
        if (!saved) {
          return;
        }
      }
      const { padoPath, mingwPath } = getConfig();
      execFile(padoPath, ["fix", targetUri.fsPath], buildExecOptions(mingwPath), async (err, _stdout, stderr) => {
        if (isSpawnError(err)) {
          warnPadoOnce(padoPath, err);
          return;
        }
        warnedMissingPado = false;
        await vscode.commands.executeCommand("workbench.action.files.revert", targetUri);
        const reloaded = await vscode.workspace.openTextDocument(targetUri);
        client.didSave(reloaded);
        const firstLine = (stderr || "").split(/\r?\n/).find((l) => l.startsWith("pado fix:"));
        if (firstLine) {
          vscode.window.showInformationMessage(firstLine);
        }
      });
    })
  );

  // Command: Pado: Why slow
  context.subscriptions.push(
    vscode.commands.registerCommand("pado.whySlow", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor || editor.document.languageId !== "pado" || editor.document.uri.scheme !== "file") {
        vscode.window.showInformationMessage("Pado: Open a .pa file to run Pado: Why slow.");
        return;
      }
      const doc = editor.document;
      if (doc.isDirty) {
        const saved = await doc.save();
        if (!saved) {
          return;
        }
      }
      const { padoPath, libArgs, mingwPath } = getConfig();
      const stamp = `${process.pid}_${Date.now()}`;
      const tmpJson = path.join(os.tmpdir(), `pado_why_slow_${stamp}.json`);
      const tmpExe = path.join(
        os.tmpdir(),
        process.platform === "win32" ? `pado_why_slow_${stamp}.exe` : `pado_why_slow_${stamp}`
      );
      const tmpObj = path.join(os.tmpdir(), `pado_why_slow_${stamp}.o`);

      const args = ["build", "--why-slow-json", tmpJson, ...libArgs, doc.uri.fsPath, "-o", tmpExe];
      execFile(padoPath, args, buildExecOptions(mingwPath), (err, _stdout, stderr) => {
        const cleanup = () => {
          for (const p of [tmpJson, tmpExe, tmpObj]) {
            try {
              fs.unlinkSync(p);
            } catch {}
          }
        };

        if (isSpawnError(err)) {
          cleanup();
          warnPadoOnce(padoPath, err);
          return;
        }
        warnedMissingPado = false;

        if (err) {
          cleanup();
          vscode.window.showWarningMessage(
            `Pado: pado build failed; fix compile errors before running Why slow.${stderr ? "\n" + stderr.trim().split(/\r?\n/)[0] : ""}`
          );
          return;
        }

        let raw;
        try {
          raw = fs.readFileSync(tmpJson, "utf8");
        } catch (readErr) {
          cleanup();
          vscode.window.showWarningMessage(`Pado: could not read why-slow JSON: ${readErr.message}`);
          return;
        }
        cleanup();

        let findings;
        try {
          findings = JSON.parse(raw);
        } catch {
          return;
        }
        if (!Array.isArray(findings)) {
          return;
        }

        const baseName = path.basename(doc.uri.fsPath).toLowerCase();
        const infos = [];
        for (const f of findings) {
          if (!f || typeof f.pass !== "string" || !f.pass.startsWith("pado-")) {
            continue;
          }
          if (typeof f.file === "string" && path.basename(f.file).toLowerCase() !== baseName) {
            continue;
          }
          const lineIdx = Math.max(0, Math.min(doc.lineCount - 1, (f.line || 1) - 1));
          const lineText = doc.lineAt(lineIdx).text;
          const colUtf16 = utf8ByteOffsetToUtf16(lineText, Math.max(0, (f.col || 1) - 1));
          const range = new vscode.Range(lineIdx, colUtf16, lineIdx, lineText.length);
          const msg = f.hint ? `${f.reason}\nhint: ${f.hint}` : f.reason;
          const diag = new vscode.Diagnostic(range, msg, vscode.DiagnosticSeverity.Information);
          diag.source = f.pass;
          diag.code = f.kind || f.pass;
          infos.push(diag);
        }

        whySlowCollection.set(doc.uri, infos);
        vscode.window.showInformationMessage(
          infos.length === 0
            ? "Pado: Why slow found no pado-* issues in this file."
            : `Pado: Why slow found ${infos.length} issue(s) in ${path.basename(doc.uri.fsPath)}.`
        );
      });
    })
  );

  // Document lifecycle sync with `pado lsp`.
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => client.didOpen(doc, false)),
    vscode.workspace.onDidChangeTextDocument((e) => client.didChange(e)),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (doc.languageId === "pado") {
        whySlowCollection.delete(doc.uri);
        client.didSave(doc);
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId === "pado") {
        whySlowCollection.delete(doc.uri);
        client.didClose(doc);
      }
    }),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("pado.padoPath") || e.affectsConfiguration("pado.mingwPath")) {
        warnedMissingPado = false;
        client.restart();
      }
    })
  );

  for (const doc of vscode.workspace.textDocuments) {
    client.didOpen(doc, false);
  }
}

function deactivate() {
  if (activeClient) {
    const c = activeClient;
    activeClient = null;
    return c.stop();
  }
}

module.exports = { activate, deactivate };
