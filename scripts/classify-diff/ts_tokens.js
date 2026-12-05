#!/usr/bin/env node
// Compare rnav's comment/string classifier with the TypeScript compiler's
// parser, over the JSON lines TestClassifyDump writes (byte ranges, class
// 1 = comment, 2 = string). For every file the parser reads without syntax
// errors:
//
//   * every Identifier / PrivateIdentifier byte must be code;
//   * every comment, string literal and template text byte must not be;
//   * no range may be left open.
//
// Regex literals are not checked themselves (the classifier has no regex
// grammar) but a mismatch right after one is labelled so. Mismatches are
// grouped by kind; exit status 1 when there are any. Run via classify-diff.sh.
"use strict";
const fs = require("fs");
const ts = require("typescript");

const K = ts.SyntaxKind;
const STRINGY = new Set([
  K.StringLiteral, K.NoSubstitutionTemplateLiteral,
  K.TemplateHead, K.TemplateMiddle, K.TemplateTail,
]);

function byteIndex(text) {
  // UTF-16 index -> UTF-8 byte offset (one extra slot for the end).
  const out = new Int32Array(text.length + 1);
  let b = 0;
  for (let i = 0; i < text.length; i++) {
    out[i] = b;
    const c = text.charCodeAt(i);
    if (c < 0x80) b += 1;
    else if (c < 0x800) b += 2;
    else if (c >= 0xd800 && c <= 0xdbff) { b += 4; out[++i] = b - 2; } // pair: low half mid-rune
    else b += 3;
  }
  out[text.length] = b;
  return out;
}

function scriptKind(p) {
  if (/\.tsx$/.test(p)) return ts.ScriptKind.TSX;
  if (/\.jsx$/.test(p)) return ts.ScriptKind.JSX;
  if (/\.[mc]?js$/.test(p)) return ts.ScriptKind.JS;
  return ts.ScriptKind.TS;
}

const counts = new Map(), samples = new Map();
let files = 0, skipped = 0, bad = 0;
const badFiles = [];

const rows = fs.readFileSync(process.argv[2], "utf8").split("\n").filter(Boolean).map(JSON.parse);
for (const row of rows) {
  const raw = fs.readFileSync(row.path);
  let text = raw.toString("utf8");
  let bom = 0;
  if (text.charCodeAt(0) === 0xfeff) { text = text.slice(1); bom = 3; }
  const sf = ts.createSourceFile(row.path, text, ts.ScriptTarget.Latest, true, scriptKind(row.path));
  if (sf.parseDiagnostics && sf.parseDiagnostics.length) { skipped++; continue; }
  files++;
  const bi = byteIndex(text);
  const cls = new Uint8Array(raw.length);
  for (const [s, e, c] of row.ranges) cls.fill(c, s, e);
  let found = false;
  const note = (kind, line, snippet) => {
    found = true;
    counts.set(kind, (counts.get(kind) || 0) + 1);
    const list = samples.get(kind) || [];
    if (list.length < 8) list.push(`${row.path}:${line}: ${JSON.stringify(snippet.slice(0, 70))}`);
    samples.set(kind, list);
  };
  const miss = (kind, s, e) => note(kind, text.slice(0, s).split("\n").length, text.slice(s, e));
  const B = (i) => bi[i] + bom;
  for (const [s, e, c, open] of row.ranges) {
    if (open) {
      const line = raw.subarray(0, s).toString("latin1").split("\n").length;
      note(`open ${c === 1 ? "comment" : "string"}`, line, raw.subarray(s, s + 70).toString("utf8"));
    }
  }
  const seenComments = new Set();
  let prevRegex = false;
  const visitComments = (pos) => {
    for (const r of [...(ts.getLeadingCommentRanges(text, pos) || []), ...(ts.getTrailingCommentRanges(text, pos) || [])]) {
      if (seenComments.has(r.pos)) continue;
      seenComments.add(r.pos);
      for (let i = B(r.pos); i < B(r.end); i++) {
        if (!cls[i]) { miss((prevRegex ? "after a regex: " : "") + "comment byte read as code", r.pos, r.end); break; }
      }
    }
  };
  const leaf = (node) => {
    if (node.kind >= K.FirstJSDocNode && node.kind <= K.LastJSDocNode) return; // JSDoc lives in comments
    const kids = node.getChildren(sf);
    if (kids.length && node.kind !== K.JsxText) { kids.forEach(leaf); return; }
    visitComments(node.pos);
    const s = node.getStart(sf), e = node.end;
    if (node.kind === K.Identifier || node.kind === K.PrivateIdentifier) {
      for (let i = B(s); i < B(e); i++) {
        if (cls[i]) {
          miss((prevRegex ? "after a regex: " : "") + `identifier read as ${cls[i] === 1 ? "comment" : "string"}`, s, e);
          break;
        }
      }
    } else if (STRINGY.has(node.kind)) {
      for (let i = B(s); i < B(e); i++) {
        if (!cls[i]) { miss((prevRegex ? "after a regex: " : "") + `${K[node.kind]} byte read as code`, s, e); break; }
      }
    }
    if (node.kind === K.RegularExpressionLiteral) prevRegex = true;
    else if (node.kind !== K.EndOfFileToken) prevRegex = prevRegex && !(/\n/.test(text.slice(node.pos, s)));
  };
  leaf(sf);
  if (found) { bad++; badFiles.push(row.path); }
}

console.log(`ts: ${files} files compared, ${skipped} skipped (parse errors), ${bad} with mismatches`);
for (const [kind, n] of [...counts].sort((a, b) => b[1] - a[1])) {
  console.log(`\n${String(n).padStart(6)}  ${kind}`);
  for (const s of samples.get(kind)) console.log(`        ${s}`);
}
if (badFiles.length) {
  console.log(`\nfiles with mismatches${badFiles.length > 100 ? " (first 100)" : ""}:`);
  for (const p of badFiles.slice(0, 100)) console.log(`        ${p}`);
}
process.exit(counts.size ? 1 : 0);
