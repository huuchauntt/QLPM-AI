#!/usr/bin/env node
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const SRC_DIR = path.join(__dirname, "src");
const DIST_FILE = path.join(__dirname, "dist", "index.html");
const CHECK_MODE = process.argv.includes("--check");

const JS_ORDER = [
  "01-api.js",
  "02-state.js",
  "03-layout.js",
  "04-comms-rules.js",
  "05-rooms-firewall.js",
  "06-thumbs-grid.js",
  "07-remote.js",
  "08-actions-files.js",
  "09-attendance-ui.js",
  "10-dialogs.js",
  "10b-mobile.js",
  "10c-broadcast.js",
  "10d-schedule.js",
  "10e-context-menu.js",
  "10f-pairing.js",
  "10g-update.js",
  "10h-exam.js",
  "11-boot.js",
];

function readText(rel) {
  return fs.readFileSync(path.join(SRC_DIR, rel), "utf8").replace(/\r\n/g, "\n");
}

function stripCommentsAndStrings(js) {
  // Replace block/line comments and string/template literals with spaces so
  // static checks only inspect real call expressions (e.g. alert/confirm/prompt).
  return js.replace(
    /\/\*[\s\S]*?\*\/|\/\/[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`/g,
    (m) => {
      if (m.startsWith("/*") || m.startsWith("//")) return m.replace(/[^\n]/g, " ");
      return '""';
    }
  );
}

const template = readText("template.html");
const cargoToml = fs.readFileSync(path.join(__dirname, "..", "Cargo.toml"), "utf8");
const cargoVersion = cargoToml.match(/^\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m)?.[1];
const manifest = fs.readFileSync(path.join(__dirname, "..", "assets", "app.manifest"), "utf8");
if (!cargoVersion || !template.includes(`QLPM-AI v${cargoVersion}`) || !manifest.includes(`version="${cargoVersion}.0"`)) {
  console.error(`[build.mjs] Lỗi: tiêu đề giao diện/app.manifest không khớp phiên bản Cargo.toml (${cargoVersion || "không đọc được"}).`);
  process.exit(1);
}
const jsBundle = JS_ORDER.map((name) => {
  const content = readText(path.join("js", name));
  return `    // --- ${name} ---\n${content}`;
}).join("\n");

let html = template;
const replacements = {
  "<!-- @@STYLE:offline-tailwind.css@@ -->": readText("styles/offline-tailwind.css").trimEnd(),
  "<!-- @@STYLE:base.css@@ -->": readText("styles/base.css").trimEnd(),
  "<!-- @@STYLE:modals.css@@ -->": readText("styles/modals.css").trimEnd(),
  "<!-- @@STYLE:layout.css@@ -->": readText("styles/layout.css").trimEnd(),
  "<!-- @@STYLE:mobile.css@@ -->": readText("styles/mobile.css").trimEnd(),
  "<!-- @@HTML:icons.svg@@ -->": readText("partials/icons.svg").trimEnd(),
  "<!-- @@HTML:body.html@@ -->": readText("partials/body.html").trimEnd(),
  "<!-- @@SCRIPT:bundle@@ -->": jsBundle.trimEnd(),
};

for (const [token, value] of Object.entries(replacements)) {
  if (!html.includes(token)) {
    console.error(`[build.mjs] Thiếu placeholder: ${token}`);
    process.exit(1);
  }
  html = html.replace(token, () => value);
}

// 1. Ensure token and client-mode injection placeholders stay exact.
if (!html.includes('"__QLPM_TOKEN__"')) {
  console.error('[build.mjs] Lỗi: bundle thiếu chuỗi "__QLPM_TOKEN__" cho inject_api_token.');
  process.exit(1);
}
if (!html.includes('"__QLPM_CLIENT_MODE__"')) {
  console.error('[build.mjs] Lỗi: bundle thiếu chuỗi "__QLPM_CLIENT_MODE__" cho inject_client_mode.');
  process.exit(1);
}

// 2. Ensure 100% offline (no CDN / external scripts or stylesheets).
const forbiddenPatterns = [
  /cdn\.tailwindcss\.com/i,
  /unpkg\.com/i,
  /jsdelivr\.net/i,
  /<script[^>]+src=["']https?:\/\//i,
  /<link[^>]+rel=["']stylesheet["'][^>]+href=["']https?:\/\//i,
];
for (const re of forbiddenPatterns) {
  if (re.test(html)) {
    console.error(`[build.mjs] Lỗi: phát hiện tài nguyên CDN/online bị cấm (${re}).`);
    process.exit(1);
  }
}

// 3. Ensure no native alert()/confirm()/prompt() calls remain in JS sources.
const strippedJs = stripCommentsAndStrings(jsBundle);
const dialogCallMatch = strippedJs.match(/\b(?:window\.)?(?:alert|confirm|prompt)\s*\(/);
if (dialogCallMatch) {
  console.error(`[build.mjs] Lỗi: vẫn còn hộp thoại gốc bị cấm: ${dialogCallMatch[0]}`);
  process.exit(1);
}

// 4. Verify JavaScript syntax with `node --check`.
const tmpFile = path.join(os.tmpdir(), `qlpm_ui_check_${process.pid}_${Date.now()}.js`);
try {
  fs.writeFileSync(tmpFile, jsBundle, "utf8");
  execFileSync(process.execPath, ["--check", tmpFile], { stdio: "inherit" });
} finally {
  try { fs.unlinkSync(tmpFile); } catch {}
}

if (CHECK_MODE) {
  if (!fs.existsSync(DIST_FILE)) {
    console.error(`[build.mjs] --check lỗi: không tìm thấy ${DIST_FILE}`);
    process.exit(1);
  }
  const existing = fs.readFileSync(DIST_FILE, "utf8").replace(/\r\n/g, "\n");
  if (existing !== html) {
    console.error("[build.mjs] --check lỗi: teacher-ui/dist/index.html lệch với teacher-ui/src/. Hãy chạy `node teacher-ui/build.mjs`.");
    process.exit(1);
  }
  console.log(`[build.mjs] OK (--check): ${DIST_FILE} đồng bộ, offline, JS hợp lệ, 0 alert/confirm/prompt (${Buffer.byteLength(html, "utf8")} bytes).`);
} else {
  fs.mkdirSync(path.dirname(DIST_FILE), { recursive: true });
  fs.writeFileSync(DIST_FILE, html, "utf8");
  console.log(`[build.mjs] Đã build ${DIST_FILE} (${Buffer.byteLength(html, "utf8")} bytes).`);
}
