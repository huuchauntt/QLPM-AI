// Kiểm thử giao diện phòng chờ kiểu B (v1.9.0):
//   node teacher-ui/tests/exam-lobby.test.mjs
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (rel) => fs.readFileSync(path.join(here, "..", rel), "utf8");
const exam = read("src/js/10h-exam.js");
const body = read("src/partials/body.html");
const dist = read("dist/index.html");

// Tab Tổ chức & Thu bài có đủ mở/bắt đầu đồng loạt/đóng + nhật ký danh tính.
for (const needle of [
  "Phòng chờ học sinh tự chọn tên (kiểu B)",
  'id="exam-lobby-open"',
  'onclick="examLobbyOpen()"',
  'id="exam-lobby-start"',
  'onclick="examLobbyStart()"',
  'id="exam-lobby-close"',
  'onclick="examLobbyClose()"',
  'id="exam-identity-log"',
  "vắng/miễn thi không chọn được",
]) {
  assert(body.includes(needle), `body.html thiếu: ${needle}`);
  assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
}

// API phòng chờ + thao tác từng học sinh trong bảng ca chờ.
for (const needle of [
  "/api/exam/lobby-open",
  "/api/exam/lobby-close",
  "/api/exam/lobby-start",
  "/api/exam/lobby-assign",
  "/api/exam/lobby-unlock",
  "/api/exam/lobby-attendance",
  "Mở khóa chọn nhầm",
  "Xác nhận thay",
  "Nhật ký danh tính phòng chờ",
  "examIdentityLabel",
  "lobbySelections",
]) {
  assert(exam.includes(needle), `10h-exam.js thiếu: ${needle}`);
  assert(dist.includes(needle), `dist/index.html chưa build lại, thiếu: ${needle}`);
}

console.log("exam-lobby.test.mjs: OK (tab Tổ chức mở/bắt đầu/đóng phòng chờ, gán/chuyển/mở khóa/vắng-miễn, nhật ký danh tính, dist đồng bộ)");
