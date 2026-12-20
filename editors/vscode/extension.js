"use strict";

const vscode = require("vscode");
const { execFile } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

/**
 * Converts a UTF-8 byte offset within `text` into a UTF-16 code unit offset.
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

/**
 * Converts a UTF-8 byte offset within `text` directly into a `vscode.Position`
 * without querying a live (possibly modified) `TextDocument`.
 */
function byteOffsetToPosition(text, byteOffset) {
  const targetUtf16 = utf8ByteOffsetToUtf16(text, byteOffset);
  let line = 0;
  let lineStart = 0;
  for (let i = 0; i < targetUtf16 && i < text.length; i++) {
    const ch = text.charCodeAt(i);
    if (ch === 10) {
      line += 1;
      lineStart = i + 1;
    } else if (ch === 13) {
      if (i + 1 < text.length && text.charCodeAt(i + 1) === 10) {
        if (i + 1 < targetUtf16) {
          i += 1;
          line += 1;
          lineStart = i + 1;
        }
      } else {
        line += 1;
        lineStart = i + 1;
      }
    }
  }
  return new vscode.Position(line, targetUtf16 - lineStart);
}

function spanToRangeFromText(text, span) {
  if (!span || typeof span.start !== "number" || typeof span.end !== "number") {
    return new vscode.Range(0, 0, 0, 0);
  }
  return new vscode.Range(
    byteOffsetToPosition(text, span.start),
    byteOffsetToPosition(text, span.end)
  );
}

function getConfig() {
  const cfg = vscode.workspace.getConfiguration("ks");
  const kscPath = cfg.get("kscPath", "ksc") || "ksc";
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
  return { kscPath, libArgs, mingwPath };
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
  // Node execFile sets `err.code` to a string (e.g. "ENOENT", "EACCES") on spawn failure,
  // whereas a normal non-zero exit code sets `err.code` to a number.
  return Boolean(err && typeof err.code === "string");
}

function isSameFilePath(diagFile, docFsPath) {
  if (typeof diagFile !== "string" || diagFile.length === 0) {
    return true;
  }
  if (diagFile === "<prelude>" || diagFile.startsWith("std/") || diagFile.startsWith("std\\")) {
    return false;
  }
  return path.resolve(diagFile).toLowerCase() === path.resolve(docFsPath).toLowerCase();
}

function activate(context) {
  const diagCollection = vscode.languages.createDiagnosticCollection("ks");
  const whySlowCollection = vscode.languages.createDiagnosticCollection("ks-why-slow");
  context.subscriptions.push(diagCollection, whySlowCollection);

  // Maps document URI string -> { version, entries: Array<{ diagnostic, fixes }> }
  // Each stored fix edit already holds a resolved `vscode.Range` from the checked text.
  const fixStore = new Map();
  // Maps document URI string -> latest check sequence number (to ignore stale out-of-order results).
  const checkSeq = new Map();
  let warnedMissingKsc = false;

  function warnKscOnce(kscPath, err) {
    if (warnedMissingKsc) {
      return;
    }
    warnedMissingKsc = true;
    const detail = err && err.code === "ENOENT"
      ? `Could not find "${kscPath}". Set "ks.kscPath" in VS Code settings or add ksc to PATH.`
      : `Failed to start "${kscPath}": ${err ? err.message : "unknown error"}`;
    vscode.window.showWarningMessage(`KS-Lang: ${detail}`);
  }

  function runCheck(doc) {
    if (!doc || doc.languageId !== "ks" || doc.uri.scheme !== "file") {
      return;
    }
    const uriKey = doc.uri.toString();
    const seq = (checkSeq.get(uriKey) || 0) + 1;
    checkSeq.set(uriKey, seq);

    const checkedVersion = doc.version;
    const checkedText = doc.getText();
    const { kscPath, libArgs, mingwPath } = getConfig();
    const args = ["check", "--error-format=json", ...libArgs, doc.uri.fsPath];

    execFile(kscPath, args, buildExecOptions(mingwPath), (err, _stdout, stderr) => {
      if (checkSeq.get(uriKey) !== seq) {
        return;
      }
      if (isSpawnError(err)) {
        warnKscOnce(kscPath, err);
        return;
      }
      warnedMissingKsc = false;

      const diagnostics = [];
      const storedFixes = [];
      const lines = (stderr || "").split(/\r?\n/);

      for (const line of lines) {
        const trimmed = line.trim();
        if (!trimmed.startsWith("{")) {
          continue;
        }
        let obj;
        try {
          obj = JSON.parse(trimmed);
        } catch {
          continue;
        }
        if (!obj || typeof obj.message !== "string") {
          continue;
        }

        const localFile = isSameFilePath(obj.file, doc.uri.fsPath);
        let range;
        let msg = obj.hint ? `${obj.message}\nhint: ${obj.hint}` : obj.message;

        if (localFile) {
          range = spanToRangeFromText(checkedText, obj.span);
        } else {
          // Non-local diagnostic (e.g. std/*.ks, <prelude>, or another module):
          // show on line 1 of this document with `<file>:<line>:<col>: ` prefix,
          // and never apply its byte span to this document's text.
          const firstLineEnd = checkedText.search(/\r|\n/);
          const line1Len = firstLineEnd === -1 ? checkedText.length : firstLineEnd;
          range = new vscode.Range(0, 0, 0, line1Len);
          const lineNum =
            obj.span && typeof obj.span.line_start === "number" ? obj.span.line_start : 1;
          const colNum =
            obj.span && typeof obj.span.col_start === "number" ? obj.span.col_start : 1;
          msg = `${obj.file}:${lineNum}:${colNum}: ${msg}`;
        }

        const severity =
          obj.severity === "warning"
            ? vscode.DiagnosticSeverity.Warning
            : vscode.DiagnosticSeverity.Error;
        const diag = new vscode.Diagnostic(range, msg, severity);
        diag.source = "ksc";
        if (obj.code) {
          diag.code = obj.code;
        }
        diagnostics.push(diag);

        if (localFile && Array.isArray(obj.fixes) && obj.fixes.length > 0) {
          const resolvedFixes = [];
          for (const fix of obj.fixes) {
            if (!Array.isArray(fix.edits) || fix.edits.length === 0) {
              continue;
            }
            const resolvedEdits = fix.edits.map((e) => ({
              range: spanToRangeFromText(checkedText, e.span),
              replacement: typeof e.replacement === "string" ? e.replacement : "",
            }));
            resolvedFixes.push({
              label: fix.label || "Apply KS fix",
              applicability: fix.applicability,
              edits: resolvedEdits,
            });
          }
          if (resolvedFixes.length > 0) {
            storedFixes.push({ diagnostic: diag, fixes: resolvedFixes });
          }
        }
      }

      diagCollection.set(doc.uri, diagnostics);
      fixStore.set(uriKey, { version: checkedVersion, entries: storedFixes });
    });
  }

  // CodeActionProvider: offer quick fixes only when document version still matches the checked version.
  const codeActionProvider = {
    provideCodeActions(doc, range, context) {
      const stored = fixStore.get(doc.uri.toString());
      if (!stored || stored.version !== doc.version || stored.entries.length === 0) {
        return [];
      }
      const actions = [];

      for (const entry of stored.entries) {
        const matchesContext =
          context.diagnostics.includes(entry.diagnostic) ||
          Boolean(entry.diagnostic.range.intersection(range));
        if (!matchesContext) {
          continue;
        }
        for (const fix of entry.fixes) {
          const action = new vscode.CodeAction(fix.label, vscode.CodeActionKind.QuickFix);
          action.diagnostics = [entry.diagnostic];
          action.isPreferred = fix.applicability === "machine-applicable";

          const edit = new vscode.WorkspaceEdit();
          for (const e of fix.edits) {
            edit.replace(doc.uri, e.range, e.replacement);
          }
          action.edit = edit;
          actions.push(action);
        }
      }
      return actions;
    },
  };

  context.subscriptions.push(
    vscode.languages.registerCodeActionsProvider(
      { language: "ks", scheme: "file" },
      codeActionProvider,
      { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] }
    )
  );

  // Command: KS: Fix file
  context.subscriptions.push(
    vscode.commands.registerCommand("ks.fixFile", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor || editor.document.languageId !== "ks" || editor.document.uri.scheme !== "file") {
        vscode.window.showInformationMessage("KS-Lang: Open a .ks file to run KS: Fix file.");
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
      const { kscPath, mingwPath } = getConfig();
      execFile(kscPath, ["fix", targetUri.fsPath], buildExecOptions(mingwPath), async (err, _stdout, stderr) => {
        if (isSpawnError(err)) {
          warnKscOnce(kscPath, err);
          return;
        }
        warnedMissingKsc = false;
        await vscode.commands.executeCommand("workbench.action.files.revert", targetUri);
        const reloaded = await vscode.workspace.openTextDocument(targetUri);
        runCheck(reloaded);
        const firstLine = (stderr || "").split(/\r?\n/).find((l) => l.startsWith("ksc fix:"));
        if (firstLine) {
          vscode.window.showInformationMessage(firstLine);
        }
      });
    })
  );

  // Command: KS: Why slow
  context.subscriptions.push(
    vscode.commands.registerCommand("ks.whySlow", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor || editor.document.languageId !== "ks" || editor.document.uri.scheme !== "file") {
        vscode.window.showInformationMessage("KS-Lang: Open a .ks file to run KS: Why slow.");
        return;
      }
      const doc = editor.document;
      if (doc.isDirty) {
        const saved = await doc.save();
        if (!saved) {
          return;
        }
      }
      const { kscPath, libArgs, mingwPath } = getConfig();
      const stamp = `${process.pid}_${Date.now()}`;
      const tmpJson = path.join(os.tmpdir(), `ks_why_slow_${stamp}.json`);
      const tmpExe = path.join(
        os.tmpdir(),
        process.platform === "win32" ? `ks_why_slow_${stamp}.exe` : `ks_why_slow_${stamp}`
      );
      const tmpObj = path.join(os.tmpdir(), `ks_why_slow_${stamp}.o`);

      const args = ["build", "--why-slow-json", tmpJson, ...libArgs, doc.uri.fsPath, "-o", tmpExe];
      execFile(kscPath, args, buildExecOptions(mingwPath), (err, _stdout, stderr) => {
        const cleanup = () => {
          for (const p of [tmpJson, tmpExe, tmpObj]) {
            try {
              fs.unlinkSync(p);
            } catch {}
          }
        };

        if (isSpawnError(err)) {
          cleanup();
          warnKscOnce(kscPath, err);
          return;
        }
        warnedMissingKsc = false;

        if (err) {
          cleanup();
          vscode.window.showWarningMessage(
            `KS-Lang: ksc build failed; fix compile errors before running Why slow.${stderr ? "\n" + stderr.trim().split(/\r?\n/)[0] : ""}`
          );
          return;
        }

        let raw;
        try {
          raw = fs.readFileSync(tmpJson, "utf8");
        } catch (readErr) {
          cleanup();
          vscode.window.showWarningMessage(`KS-Lang: could not read why-slow JSON: ${readErr.message}`);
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
          if (!f || typeof f.pass !== "string" || !f.pass.startsWith("ks-")) {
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
            ? "KS: Why slow found no ks-* issues in this file."
            : `KS: Why slow found ${infos.length} issue(s) in ${path.basename(doc.uri.fsPath)}.`
        );
      });
    })
  );

  // Listeners: open, save, close, config change.
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => runCheck(doc)),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (doc.languageId === "ks") {
        whySlowCollection.delete(doc.uri);
        runCheck(doc);
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      const uriKey = doc.uri.toString();
      diagCollection.delete(doc.uri);
      whySlowCollection.delete(doc.uri);
      fixStore.delete(uriKey);
      checkSeq.delete(uriKey);
    }),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("ks.kscPath") || e.affectsConfiguration("ks.mingwPath")) {
        warnedMissingKsc = false;
      }
    })
  );

  // Check already-open .ks documents on activation.
  for (const doc of vscode.workspace.textDocuments) {
    runCheck(doc);
  }
}

function deactivate() {}

module.exports = { activate, deactivate };
