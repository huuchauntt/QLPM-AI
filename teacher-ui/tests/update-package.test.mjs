// Kiểm thử giao diện chọn gói cập nhật học sinh v1.12.0.
import assert from "node:assert/strict";
import fs from "node:fs";

const body = fs.readFileSync(new URL("../src/partials/body.html", import.meta.url), "utf8");
const js = fs.readFileSync(new URL("../src/js/10g-update.js", import.meta.url), "utf8");
const dist = fs.readFileSync(new URL("../dist/index.html", import.meta.url), "utf8");

for (const text of [
  "Chọn file cập nhật…",
  "Dùng file cạnh máy giáo viên",
  "Giữ nguyên cấu hình",
  "server_data",
  "update-package-card",
  "pickUpdatePackage()",
  "useAdjacentUpdatePackage()",
]) {
  assert.ok(body.includes(text) || js.includes(text), `thiếu ${text} trong nguồn giao diện`);
  assert.ok(dist.includes(text), `thiếu ${text} trong dist, cần chạy node teacher-ui/build.mjs`);
}
assert.ok(js.includes("/api/update/package/pick"));
assert.ok(js.includes("/api/update/package/adjacent"));
assert.ok(js.includes("package_ready"));
assert.ok(js.includes("package_sha256"));
assert.ok(js.includes("startBtn.disabled = demo || !ready || active || !!updateExamBlocker"));
console.log("update-package.test.mjs OK");
