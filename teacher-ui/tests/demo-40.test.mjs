// Demo 40 máy/4 dãy dùng chung giao diện thật: đủ trạng thái, đủ trường
// như máy thật, di trú layout mẫu cũ, nhãn dữ liệu giả ở mọi panel và
// không còn chữ mẫu cũ trong giao diện.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (rel) => readFileSync(join(root, rel), "utf8");

// --- Dữ liệu mẫu thật (chạy buildDemoStations trong 02-state.js) ---
const stateJs = read("teacher-ui/src/js/02-state.js");
const demoSrc = stateJs.slice(0, stateJs.indexOf("let liveMode = false;"));
const { DEFAULT_ROWS, DEFAULT_STATIONS, DEMO_MACHINE_COUNT } = new Function(
  `${demoSrc}; return { DEFAULT_ROWS, DEFAULT_STATIONS, DEMO_MACHINE_COUNT };`)();
assert.equal(DEMO_MACHINE_COUNT, 40);
assert.deepEqual(DEFAULT_ROWS, ["Dãy 1", "Dãy 2", "Dãy 3", "Dãy 4"]);
assert.equal(DEFAULT_STATIONS.length, 40, "Demo đủ 40 máy");
for (const row of DEFAULT_ROWS) {
  assert.equal(DEFAULT_STATIONS.filter(s => s.row === row).length, 10, `${row} đủ 10 máy`);
}
const online = DEFAULT_STATIONS.filter(s => s.status !== "offline");
assert.ok(online.length >= 35, "phần lớn máy trực tuyến như phòng thật");
assert.ok(DEFAULT_STATIONS.some(s => s.hand), "có máy giơ tay");
assert.ok(DEFAULT_STATIONS.some(s => s.alert && s.violationsCount > 0), "có máy vi phạm/cảnh báo");
assert.ok(DEFAULT_STATIONS.some(s => s.locked && !s.blank), "có máy khóa màn hình");
assert.ok(DEFAULT_STATIONS.some(s => s.blank), "có máy che màn");
assert.ok(DEFAULT_STATIONS.some(s => s.status === "offline"), "có máy mất kết nối");
assert.ok(DEFAULT_STATIONS.some(s => s.checkin_pending), "có máy chờ điểm danh");
assert.ok(DEFAULT_STATIONS.some(s => s.student_message), "có máy có tin nhắn");
assert.ok(DEFAULT_STATIONS.some(s => s.chat_enabled), "có máy mở giao tiếp");
assert.ok(DEFAULT_STATIONS.some(s => s.bubble_enabled), "có máy bật bong bóng");
assert.ok(DEFAULT_STATIONS.some(s => s.submitted && s.collectedFiles.length), "có máy đã nộp");
assert.ok(DEFAULT_STATIONS.some(s => s.status !== "offline" && !s.submitted), "có máy chưa nộp");
assert.ok(DEFAULT_STATIONS.some(s => s.rules.internet_lock === true), "có khóa Internet");
assert.ok(DEFAULT_STATIONS.some(s => s.rules.app_lock === true), "có khóa phần mềm");
assert.ok(DEFAULT_STATIONS.some(s => s.rules.sensitive_keywords === true), "có khóa nội dung nhạy cảm");
assert.ok(DEFAULT_STATIONS.some(s => s.rules.coccoc_lock === true), "có khóa Cốc Cốc");
assert.ok(DEFAULT_STATIONS.some(s => s.usb_locked === true), "có khóa USB");
assert.ok(DEFAULT_STATIONS.some(s => s.usb_lock_error), "có máy lỗi USB để xem cảnh báo");
for (const s of DEFAULT_STATIONS) {
  for (const field of ["uid", "machineId", "machine_number", "id", "row", "hostname",
    "user_name", "student", "mac", "peerAddr", "appType", "appName", "app",
    "runningApps", "cpu", "ram", "status", "rules", "hand", "student_message",
    "checkin_pending", "usb_locked", "agent_version", "update_supported",
    "collected_dir", "last_collect_summary", "alert", "locked", "blank",
    "submitted", "collectedFiles", "hasThumb", "violationsCount", "examSet"]) {
    assert.ok(field in s, `máy ${s.machine_number} thiếu trường ${field} như máy thật`);
  }
  assert.match(s.machine_number, /^\d{2}$/);
  assert.ok(s.hostname && s.mac, "có hostname/MAC mẫu");
  if (s.status !== "offline") {
    assert.ok(s.user_name && s.runningApps.length && s.cpu > 0 && s.ram > 0,
      `máy ${s.machine_number} trực tuyến có user/app/CPU/RAM`);
  }
}
const demoText = JSON.stringify(DEFAULT_STATIONS).toLowerCase();
assert.ok(!demoText.includes("python"), "Demo không có Python (phòng thầy không cài Python)");
for (const app of ["word", "excel", "powerpoint", "scratch", "libreoffice", "chrome"]) {
  assert.ok(demoText.includes(app), `Demo có ứng dụng phòng Tin: ${app}`);
}

// --- Di trú layout mẫu cũ, không phá layout thật/khác mẫu cũ ---
const layoutJs = read("teacher-ui/src/js/03-layout.js");
const migSrc = layoutJs.slice(layoutJs.indexOf("function isLegacyDemoLayout"),
  layoutJs.indexOf("function saveLayoutToStorage"));
const store = new Map();
const legacy = {
  rows: ["Dãy 1", "Dãy 2"],
  stations: Array.from({ length: 12 }, (_, i) => ({
    uid: `s${i + 1}`, machineId: `MAY${String(i + 1).padStart(2, "0")}`,
    id: `MÁY ${String(i + 1).padStart(2, "0")}` }))
};
store.set("k", JSON.stringify(legacy));
const mig = new Function("localStorage", "STORAGE_KEY", "DEFAULT_ROWS",
  "DEFAULT_STATIONS", "DEMO_LAYOUT_VERSION",
  `let rows = [...DEFAULT_ROWS]; let stations = JSON.parse(JSON.stringify(DEFAULT_STATIONS));
   ${migSrc}; loadLayoutFromStorage(); return { rows, stations };`)(
  { getItem: k => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
  "k", DEFAULT_ROWS, DEFAULT_STATIONS, 2);
assert.equal(mig.stations.length, 40, "layout mẫu cũ di trú thành 40 máy");
assert.equal(mig.rows.length, 4, "layout mẫu cũ di trú thành 4 dãy");
assert.equal(JSON.parse(store.get("k")).demoLayoutVersion, 2, "ghi dấu phiên bản layout Demo mới");
assert.match(layoutJs, /liveMeta/, "layout thật vẫn ở khóa riêng theo phòng");
assert.match(layoutJs, /4 dãy, 40 máy mẫu/);

// --- Nhãn Demo + panel dùng chung, lệnh không chạy thật ---
const roomsJs = read("teacher-ui/src/js/05-rooms-firewall.js");
const gridJs = read("teacher-ui/src/js/06-thumbs-grid.js");
assert.ok(roomsJs.includes("Xem thử Demo · 40 máy mẫu"), "badge Demo 40 máy mẫu");
assert.ok(roomsJs.includes("cùng giao diện thật, chỉ khác dữ liệu giả"), "badge/log nêu cùng giao diện thật");
assert.ok(gridJs.includes("Xem thử Demo · 40 máy mẫu"), "nút xem thử 40 máy mẫu");
for (const [file, needle] of [
  ["teacher-ui/src/js/10h-exam.js", "ca kiểm tra mẫu đủ 5 tab"],
  ["teacher-ui/src/js/10d-schedule.js", "lịch phòng mẫu"],
  ["teacher-ui/src/js/10g-update.js", "Gói cập nhật mẫu · dữ liệu giả"],
  ["teacher-ui/src/js/10b-mobile.js", "không tạo QR/PIN thật"],
  ["teacher-ui/src/js/10f-pairing.js", "không tạo mã ghép nối thật"],
  ["teacher-ui/src/js/10c-broadcast.js", "không chiếu thật tới máy học sinh"],
  ["teacher-ui/src/js/08-actions-files.js", "không đọc thư mục/file thật"],
  ["teacher-ui/src/js/09-attendance-ui.js", "Không đọc/lưu điểm danh thật"],
  ["teacher-ui/src/js/07-remote.js", "không phải ảnh màn hình thật"],
  ["teacher-ui/src/js/10e-context-menu.js", "không thu hồi khóa thiết bị"],
]) {
  assert.ok(read(file).includes(needle), `${file} ghi rõ Demo: ${needle}`);
}
// Panel Cài máy/Hồ sơ phòng/Lịch trong Demo không gọi API thật.
assert.match(read("teacher-ui/src/js/10f-pairing.js"), /demoPairingGuard\("tạo mã ghép nối"\)/);
assert.match(roomsJs, /không chuyển phòng thật trong Demo/);
assert.match(read("teacher-ui/src/js/10d-schedule.js"), /không lưu lịch thật/);

// --- Không còn chữ mẫu cũ trong giao diện nguồn ---
const srcFiles = [];
for (const dir of ["teacher-ui/src/js", "teacher-ui/src/partials"]) {
  for (const name of readdirSync(join(root, dir))) srcFiles.push(`${dir}/${name}`);
}
for (const file of srcFiles) {
  const text = read(file);
  assert.ok(!text.includes("12 máy mẫu"), `${file} không còn chữ mẫu cũ`);
  assert.ok(!text.includes("Xem thử 12"), `${file} không còn nút xem thử cũ`);
}

// --- Bố cục 1366x768: 40 máy 4 dãy chọn 10 cột (logic thật) ---
const fitSrc = gridJs.slice(gridJs.indexOf("function computeFitColsFor"),
  gridJs.indexOf("function computeFitCols("));
const computeFitColsFor = new Function("GRID_COLS_MIN", "GRID_COLS_MAX", "gridCols",
  `${fitSrc}; return computeFitColsFor;`)(3, 10, 4);
assert.equal(computeFitColsFor([10, 10, 10, 10], 1338, 622, true, false), 10,
  "40 máy 4 dãy ở vùng lưới 1366x768 = 10 cột, vừa một khung hình");

// --- Từng panel Demo giống thật + không lọt dữ liệu thật ---
const examJs = read("teacher-ui/src/js/10h-exam.js");
for (const needle of ["demoExamState", "activateDemoExam", "restoreLiveExam",
  "examApi(path", "không gọi máy chủ kiểm tra thật trong Demo",
  "Không đọc/tải phiếu chấm thật", "Không đọc gói đề/sao lưu thật",
  "phổ điểm/phúc khảo", "chấm tự luận/thực hành", "demo-ca-7a9"]) {
  assert.ok(examJs.includes(needle), `panel Kiểm tra Demo chứa ${needle}`);
}
for (const fn of ["examSaveEssayScore", "examSaveAllEssayScores", "examSavePracticalScore",
  "examAcceptPracticalAuto", "examPracticalAutosave", "examTransfer",
  "examHandleViolation", "examCorrectAnswer", "examGradingFileChosen"]) {
  const at = examJs.indexOf(`function ${fn}`);
  assert.ok(at >= 0 && examJs.slice(at, at + 500).includes("examIsDemo()"),
    `${fn} có cổng Demo trước API thật`);
}
const filesJs = read("teacher-ui/src/js/08-actions-files.js");
for (const needle of ["DEMO_SEND_FILES", "BaiThucHanh_Tin7.docx", "mô phỏng gửi cả thư mục mẫu", "[Demo] Đã khóa chuột"]) {
  assert.ok(filesJs.includes(needle), `Gửi/Thu Demo chứa ${needle}`);
}
const mobileJs = read("teacher-ui/src/js/10b-mobile.js");
for (const needle of ["demoMobileLanStatus", "QR mẫu", "654321", "không mở cổng Điện thoại LAN"]) {
  assert.ok(mobileJs.includes(needle), `Điện thoại Demo chứa ${needle}`);
}
const bcJs = read("teacher-ui/src/js/10c-broadcast.js");
for (const needle of ["seedDemoBroadcast", "trạng thái chiếu mẫu", "h264_count", "audio_packets_sent"]) {
  assert.ok(bcJs.includes(needle), `Trình chiếu Demo chứa ${needle}`);
}
const logJs = read("teacher-ui/src/js/09-attendance-ui.js");
assert.ok(!logJs.includes("entry.pending = true"), "log Demo không pending gửi lên server thật");
assert.ok(logJs.includes("!!l.demo === demo"), "nhật ký lọc riêng Demo/Live");
assert.ok(read("teacher-ui/src/partials/body.html").includes("LibreOffice</button>"), "không còn nút Python IDLE");
assert.ok(!read("teacher-ui/src/partials/body.html").includes("Python IDLE"), "panel mở app không có Python");
const onlineDemo = DEFAULT_STATIONS.filter(s => s.status !== "offline");
assert.ok(onlineDemo.filter(s => s.rules.app_lock).length >= 32, "đa số máy mẫu khóa SafeGuard mặc định");
assert.ok(onlineDemo.filter(s => !s.rules.internet_lock).length >= 32, "đa số máy mẫu mở Internet mặc định");
assert.ok(onlineDemo.filter(s => !s.usb_locked).length >= 32, "đa số máy mẫu mở USB mặc định");

const roomsJs2 = read("teacher-ui/src/js/05-rooms-firewall.js");
for (const needle of ["enterDemoAfterDisconnect", "dữ liệu thật gần nhất đã được ẩn",
  "liveBackgroundWarning", "phiên Trình chiếu thật vẫn đang chạy ở nền",
  "clearSensitiveDemoInputs", "refreshPanelsForMode"]) {
  assert.ok(roomsJs2.includes(needle), `chuyển chế độ Demo chứa ${needle}`);
}
assert.ok(read("teacher-ui/src/js/10b-mobile.js").includes("Phòng Tin học mẫu (Demo)"),
  "drawer điện thoại Demo chỉ hiện phòng mẫu");
assert.ok(read("teacher-ui/src/js/10b-mobile.js").includes("Đã mô phỏng ${label}"),
  "nút nhanh Điều khiển HD mô phỏng trong Demo");
assert.ok(read("teacher-ui/src/js/08-actions-files.js").includes("máy mẫu tự trực tuyến lại"),
  "khởi động lại Demo tự trực tuyến lại");
assert.ok(read("teacher-ui/src/js/10d-schedule.js").includes("demoScheduleCache"),
  "lịch Demo giữ sửa/xóa trong phiên xem");

// --- Dist đồng bộ ---
const dist = read("teacher-ui/dist/index.html");
for (const needle of ["Xem thử Demo · 40 máy mẫu", "DEMO_MACHINE_COUNT = 40",
  "Phòng Tin học mẫu (Demo)", "Gói cập nhật mẫu · dữ liệu giả"]) {
  assert.ok(dist.includes(needle), `dist chứa ${needle}`);
}
assert.ok(!dist.includes("12 máy mẫu"), "dist không còn chữ mẫu cũ");
console.log("demo-40: OK");
