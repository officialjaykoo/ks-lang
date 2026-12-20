"use strict";

const vscode = require("vscode");
const { execFile } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

/**
 * Converts a UTF-8 byte offset within `text` into a UTF-16 code unit offset
 * suitable for `TextDocument.positionAt`.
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

function spanToRange(doc, text, span) {
  if (!span || typeof span.start !== "number" || typeof span.end !== "number") {
    return new vscode.Range(0, 0, 0, 0);
  }
  const start = doc.positionAt(utf8ByteOffsetToUtf16(text, span.start));
  const end = doc.positionAt(utf8ByteOffsetToUtf16(text, span.end));
  return new vscode.Range(start, end);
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
  return { kscPath, libArgs };
}

function isSpawnError(err) {
  // Node execFile sets `err.code` to a string (e.g. "ENOENT", "EACCES") on spawn failure,
  // whereas a normal non-zero exit code sets `err.code` to a number.
  return Boolean(err && typeof err.code === "string");
}

function activate(context) {
  const diagCollection = vscode.languages.createDiagnosticCollection("ks");
  const whySlowCollection = vscode.languages.createDiagnosticCollection("ks-why-slow");
  context.subscriptions.push(diagCollection, whySlowCollection);

  // Maps document URI string -> array of { diagnostic, fixes }
  const fixStore = new Map();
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
    const { kscPath, libArgs } = getConfig();
    const args = ["check", "--error-format=json", ...libArgs, doc.uri.fsPath];

    execFile(kscPath, args, { windowsHide: true, maxBuffer: 10 * 1024 * 1024 }, (err, _stdout, stderr) => {
      if (isSpawnError(err)) {
        warnKscOnce(kscPath, err);
        return;
      }
      warnedMissingKsc = false;

      const text = doc.getText();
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
        // Only attach diagnostics belonging to this file (or without a specific file).
        if (
          typeof obj.file === "string" &&
          obj.file !== "<prelude>" &&
          path.resolve(obj.file).toLowerCase() !== path.resolve(doc.uri.fsPath).toLowerCase()
        ) {
          continue;
        }

        const range = spanToRange(doc, text, obj.span);
        const msg = obj.hint ? `${obj.message}\nhint: ${obj.hint}` : obj.message;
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

        if (Array.isArray(obj.fixes) && obj.fixes.length > 0) {
          storedFixes.push({ diagnostic: diag, fixes: obj.fixes });
        }
      }

      diagCollection.set(doc.uri, diagnostics);
      fixStore.set(doc.uri.toString(), storedFixes);
    });
  }

  // CodeActionProvider: offer quick fixes for stored diagnostic fixes.
  const codeActionProvider = {
    provideCodeActions(doc, range, context) {
      const entries = fixStore.get(doc.uri.toString());
      if (!entries || entries.length === 0) {
        return [];
      }
      const text = doc.getText();
      const actions = [];

      for (const entry of entries) {
        const matchesContext =
          context.diagnostics.includes(entry.diagnostic) ||
          Boolean(entry.diagnostic.range.intersection(range));
        if (!matchesContext) {
          continue;
        }
        for (const fix of entry.fixes) {
          if (!Array.isArray(fix.edits) || fix.edits.length === 0) {
            continue;
          }
          const title = fix.label || "Apply KS fix";
          const action = new vscode.CodeAction(title, vscode.CodeActionKind.QuickFix);
          action.diagnostics = [entry.diagnostic];
          action.isPreferred = fix.applicability === "machine-applicable";

          const edit = new vscode.WorkspaceEdit();
          for (const e of fix.edits) {
            const editRange = spanToRange(doc, text, e.span);
            edit.replace(doc.uri, editRange, typeof e.replacement === "string" ? e.replacement : "");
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
      if (doc.isDirty) {
        const saved = await doc.save();
        if (!saved) {
          return;
        }
      }
      const { kscPath } = getConfig();
      execFile(kscPath, ["fix", doc.uri.fsPath], { windowsHide: true, maxBuffer: 10 * 1024 * 1024 }, async (err, _stdout, stderr) => {
        if (isSpawnError(err)) {
          warnKscOnce(kscPath, err);
          return;
        }
        warnedMissingKsc = false;
        await vscode.commands.executeCommand("workbench.action.files.revert");
        runCheck(doc);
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
      const { kscPath, libArgs } = getConfig();
      const stamp = `${process.pid}_${Date.now()}`;
      const tmpJson = path.join(os.tmpdir(), `ks_why_slow_${stamp}.json`);
      const tmpExe = path.join(
        os.tmpdir(),
        process.platform === "win32" ? `ks_why_slow_${stamp}.exe` : `ks_why_slow_${stamp}`
      );
      const tmpObj = path.join(os.tmpdir(), `ks_why_slow_${stamp}.o`);

      const args = ["build", "--why-slow-json", tmpJson, ...libArgs, doc.uri.fsPath, "-o", tmpExe];
      execFile(kscPath, args, { windowsHide: true, maxBuffer: 10 * 1024 * 1024 }, (err, _stdout, stderr) => {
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
      diagCollection.delete(doc.uri);
      whySlowCollection.delete(doc.uri);
      fixStore.delete(doc.uri.toString());
    }),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("ks.kscPath")) {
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
