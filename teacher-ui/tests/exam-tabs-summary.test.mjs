// Kiểm thử giao diện đợt 4 (v1.11.0): 5 tab, phổ điểm, phúc khảo cả lớp.
//   node teacher-ui/tests/exam-tabs-summary.test.mjs
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (rel) => fs.readFileSync(path.join(here, "..", rel), "utf8");
const exam = read("src/js/10h-exam.js");
const body = read("src/partials/body.html");
const dist = read("dist/index.html");

const tabs = ["questions", "sessions", "organize", "grading", "summary"];
for (const tab of tabs) {
  for (const needle of [`id="exam-tab-btn-${tab}"`, `id="exam-tab-${tab}"`, `examSwitchTab('${tab}')`]) {
    assert(body.includes(needle), `body.html thiếu tab ${tab}: ${needle}`);
    assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
  }
}
for (const needle of [
  "1 · Ra đề &amp; Ngân hàng", "2 · Ca thi", "3 · Tổ chức &amp; Thu bài",
  "4 · Chấm bài", "5 · Tổng hợp &amp; Phúc khảo",
  'id="exam-session-banner"', 'id="exam-summary-distribution"',
  'id="exam-summary-table"', "Tải gói phúc khảo cả lớp (.zip)",
  "Xuất bảng điểm Excel", "Xuất bảng điểm CSV",
]) {
  assert(body.includes(needle), `body.html thiếu: ${needle}`);
  assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
}
// Nút xuất bảng điểm chỉ còn một vị trí chính ở tab Tổng hợp.
assert.equal((body.match(/onclick="examExport\('xlsx'\)"/g) || []).length, 1);
assert.equal((body.match(/onclick="examExport\('csv'\)"/g) || []).length, 1);
for (const needle of [
  "function examSwitchTab", "function examTabKeydown", "ArrowRight", "ArrowLeft",
  "function renderExamSessionBanner", "function renderExamSummary",
  "Giỏi", "Khá", "Đạt", "Chưa đạt", "Điểm trung bình",
  "score >= 8", "score >= 6.5", "score >= 5",
  "/api/exam/appeal-all.zip", "function examAppealAll",
]) {
  assert(exam.includes(needle), `10h-exam.js thiếu: ${needle}`);
  assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
}
console.log("exam-tabs-summary.test.mjs: OK");
