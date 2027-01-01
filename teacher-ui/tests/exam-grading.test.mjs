// Kiểm thử giao diện đợt 3 tải bài/phiếu chấm (v1.10.0):
//   node teacher-ui/tests/exam-grading.test.mjs
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (rel) => fs.readFileSync(path.join(here, "..", rel), "utf8");
const exam = read("src/js/10h-exam.js");
const body = read("src/partials/body.html");
const dist = read("dist/index.html");

for (const needle of [
  "Tải gói bài làm (.zip)",
  "Tải phiếu chấm Excel",
  "Chọn phiếu đã chấm",
  "Tải phiếu lên tổng hợp",
  'id="exam-grading-file"',
  'id="exam-grading-preview"',
  'id="exam-essay-filter"',
  "Lưu tất cả điểm tự luận",
  "submissions.zip",
  "grading-sheet.xlsx",
  "để trống cột Điểm chấm là giữ nguyên điểm cũ",
  "nhập dấu - là xóa điểm đã chấm",
]) {
  assert(body.includes(needle), `body.html thiếu: ${needle}`);
  assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
}
for (const needle of [
  "/api/exam/grading-import-preview",
  "/api/exam/grading-import",
  "/api/exam/essay-scores-bulk",
  "/api/exam/practical-file-download",
  "Tải / xem file này",
  "exam-grading-confirm-clear",
  "confirm_clear",
  "Giữ nguyên",
  "Xóa điểm",
  "Hướng dẫn chấm:",
  "của cả lớp",
  "Thang 10 sau tổng hợp",
]) {
  assert(exam.includes(needle), `10h-exam.js thiếu: ${needle}`);
  assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
}
console.log("exam-grading.test.mjs: OK");
