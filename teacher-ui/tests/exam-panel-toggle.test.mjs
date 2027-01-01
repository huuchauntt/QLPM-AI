// Kiểm thử nút Kiểm tra mở được panel (thầy báo nút chết 31/12/2026):
//   node teacher-ui/tests/exam-panel-toggle.test.mjs
// Nguyên nhân cũ: inline onclick mở panel, cú nhấp lan lên trình xử lý
// toàn cục 11-boot.js (nút không nằm trong danh sách loại trừ) đóng ngay.
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (rel) => fs.readFileSync(path.join(here, "..", rel), "utf8");
const exam = read("src/js/10h-exam.js");
const boot = read("src/js/11-boot.js");
const body = read("src/partials/body.html");

// Nút truyền event và toggle chặn lan truyền.
assert(body.includes('id="btn-exam-panel" type="button" onclick="toggleExamPanel(event)"'),
  "nút Kiểm tra phải truyền event cho toggleExamPanel");
assert(exam.includes("ev.stopPropagation()"), "toggleExamPanel phải chặn lan truyền");
// Trình xử lý toàn cục loại trừ nút + panel Kiểm tra.
assert(boot.includes("#btn-exam-panel, #exam-panel"),
  "11-boot.js phải loại trừ #btn-exam-panel/#exam-panel khỏi đóng-khi-nhấp-ngoài");

// Chạy thật toggleExamPanel với stub tối thiểu.
const start = exam.indexOf("    function examPanelIsOpen()");
const end = exam.indexOf("    // ---------- Bộ đề ----------", start);
assert(start >= 0 && end > start);
function stubElement(initial = []) {
  const classes = new Set(initial);
  return {
    classList: {
      add: (c) => classes.add(c),
      remove: (c) => classes.delete(c),
      contains: (c) => classes.has(c),
      toggle: (c, force) => { if (force === undefined ? !classes.has(c) : force) classes.add(c); else classes.delete(c); },
    },
    setAttribute() {}, focus() {}, tabIndex: 0, innerHTML: "", textContent: "",
  };
}
const panel = stubElement(["hidden"]);
const elements = new Map([["exam-panel", panel]]);
for (const tab of ["questions", "sessions", "organize", "grading", "summary"]) {
  elements.set(`exam-tab-${tab}`, stubElement(tab === "questions" ? [] : ["hidden"]));
  elements.set(`exam-tab-btn-${tab}`, stubElement());
}
elements.set("exam-session-banner", stubElement());
elements.set("exam-summary-distribution", stubElement());
elements.set("exam-summary-table", stubElement());
const harness = `
  let examPollTimer = null;
  let examState = { session: null, activeTab: "questions" }; let liveMode = true; let forceDemoPreview = false; function examIsDemo(){return !liveMode||forceDemoPreview;} function examDemoStatus(){}
  ${exam.slice(start, end)}
  return { toggleExamPanel, examPanelIsOpen };
`;
const api = new Function(
  "document", "closeAllPopups", "renderExamRoster", "examRequireLive",
  "loadExamList", "examBankRefreshFilters", "loadExamStatus", "loadExamSessions",
  "loadExamEssay", "loadExamPractical", "renderExamViolations", "renderExamEssay",
  "renderExamPractical", "renderExamCorrect", "renderExamStats", "escapeHtml", "icon",
  harness,
)(
  { getElementById: (id) => elements.get(id) || null },
  () => {}, () => {}, () => true,
  async () => {}, async () => {}, async () => {}, async () => {},
  async () => {}, async () => {}, () => {}, () => {}, () => {}, () => {}, () => {},
  (s) => String(s ?? ""), () => "",
);

let stopped = 0;
const ev = { stopPropagation: () => { stopped += 1; } };
await api.toggleExamPanel(ev);
assert.equal(api.examPanelIsOpen(), true, "nhấp Kiểm tra phải mở panel");
assert.equal(stopped, 1, "cú nhấp mở phải chặn lan truyền lên handler toàn cục");
await api.toggleExamPanel(ev);
assert.equal(api.examPanelIsOpen(), false, "nhấp lại phải đóng panel");
assert.equal(stopped, 2);
console.log("exam-panel-toggle.test.mjs: OK (nút Kiểm tra mở/đóng panel, không bị handler toàn cục đóng ngay)");
