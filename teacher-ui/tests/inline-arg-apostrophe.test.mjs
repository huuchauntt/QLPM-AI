// Kiểm thử hồi quy: encodeURIComponent không mã hóa dấu nháy đơn.
// Handler inline dạng decodeURIComponent('...') sẽ vỡ cú pháp với tên
// file như "Bài làm của O'Brien.docx" nếu nội suy trực tiếp kết quả
// encodeURIComponent. encodeInlineArg phải mã hóa thêm dấu nháy đơn
// và decodeURIComponent phải khôi phục đúng giá trị gốc.
//   node teacher-ui/tests/inline-arg-apostrophe.test.mjs
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (rel) => fs.readFileSync(path.join(here, "..", rel), "utf8");
const state = read("src/js/02-state.js");
const exam = read("src/js/10h-exam.js");
const schedule = read("src/js/10d-schedule.js");
const dist = read("dist/index.html");

// Trích đúng thân hàm trong mã nguồn để kiểm thử hành vi thật, không
// chép lại logic trong test.
const match = state.match(/function encodeInlineArg\(value\) \{[\s\S]*?\n    \}/);
assert(match, "02-state.js thiếu encodeInlineArg");
const encodeInlineArg = new Function(`${match[0]}; return encodeInlineArg;`)();

const samples = [
  "Bài làm của O'Brien.docx",
  "O'Brien's final (bản 2).xlsx",
  "thư mục con/Bài làm của O'Brien.docx",
  'tên "ngoặc kép" và \'nháy đơn\'.py',
  "dấu gạch chéo ngược \\ và <thẻ> & ký tự.docx",
  "phần trăm %27 không được giải mã hai lần.docx",
  "xuống\ndòng\tvà khoảng trắng.docx",
  "",
  null,
  undefined,
];
for (const sample of samples) {
  const encoded = encodeInlineArg(sample);
  assert(!encoded.includes("'"), `còn dấu nháy đơn thô: ${encoded}`);
  assert(!encoded.includes('"'), `còn dấu ngoặc kép thô: ${encoded}`);
  assert(!encoded.includes("<") && !encoded.includes(">"), `còn dấu thẻ thô: ${encoded}`);
  assert(!encoded.includes("&"), `còn dấu & thô: ${encoded}`);
  assert(!/[\s\\]/.test(encoded), `còn khoảng trắng/gạch chéo thô: ${encoded}`);
  assert.strictEqual(
    decodeURIComponent(encoded),
    String(sample ?? ""),
    `không khôi phục đúng giá trị gốc: ${JSON.stringify(sample)}`,
  );
}

// Mô phỏng đúng chuỗi handler mà trình duyệt sẽ phân tích cú pháp:
// dấu nháy đơn trong tên file không được đóng chuỗi sớm.
const filename = "Bài làm của O'Brien.docx";
const handler = `examDownloadPracticalFile(decodeURIComponent('${encodeInlineArg("máy 01")}'), decodeURIComponent('${encodeInlineArg(filename)}'))`;
let received = null;
new Function("examDownloadPracticalFile", handler)((machineId, relativePath) => {
  received = { machineId, relativePath };
});
assert.deepStrictEqual(received, { machineId: "máy 01", relativePath: filename });

// Mọi tham số dữ liệu trong handler inline của Kiểm tra và Lịch phòng
// phải đi qua encodeInlineArg; không còn mẫu dễ vỡ cũ.
for (const [name, source] of [["10h-exam.js", exam], ["10d-schedule.js", schedule]]) {
  assert(
    !source.includes("decodeURIComponent('${encodeURIComponent("),
    `${name} còn nội suy encodeURIComponent trực tiếp vào chuỗi nháy đơn`,
  );
  assert(
    !/on(?:click|input|change)="[^"]*'\$\{escapeHtml\(/.test(source),
    `${name} còn nội suy escapeHtml vào chuỗi JavaScript nháy đơn (thực thể HTML bị giải mã trước khi chạy)`,
  );
}
assert(
  exam.includes("examDownloadPracticalFile(decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(f.relative_path)}'))"),
  "nút tải lẻ file thực hành chưa dùng encodeInlineArg cho tên file",
);
assert(dist.includes("function encodeInlineArg(value)"), "dist/index.html chưa build lại encodeInlineArg");
assert(
  dist.includes("examDownloadPracticalFile(decodeURIComponent('${encodeInlineArg(item.machine_id)}'), decodeURIComponent('${encodeInlineArg(f.relative_path)}'))"),
  "dist/index.html chưa build lại nút tải lẻ file thực hành",
);

console.log("inline-arg-apostrophe.test.mjs: OK");
