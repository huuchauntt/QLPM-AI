// Giao diện 1366x768: hàng trên gọn, vừa cả phòng, nhãn trạng thái,
// lọc có Bỏ lọc, thanh lệnh chọn máy, chế độ đơn giản, cỡ chữ lớn.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (rel) => readFileSync(join(root, rel), "utf8");
const body = read("teacher-ui/src/partials/body.html");
const dist = read("teacher-ui/dist/index.html");
const layoutJs = read("teacher-ui/src/js/03-layout.js");
const rulesJs = read("teacher-ui/src/js/04-comms-rules.js");
const gridJs = read("teacher-ui/src/js/06-thumbs-grid.js");
const css = read("teacher-ui/src/styles/layout.css");

// Hàng trên không còn Cài/Cập nhật/Hồ sơ phòng/Điện thoại.
const headerHtml = body.slice(body.indexOf('<header class="topbar'),
  body.indexOf("</header>"));
// Hàng nhìn thấy = header trừ menu Cài đặt xổ xuống bên trong nó.
const topbar = headerHtml.slice(0, headerHtml.indexOf('id="settings-menu"'));
for (const gone of ["btn-install-student", "btn-student-update",
  "btn-rooms", "btn-mobile-lan"]) {
  assert.ok(!topbar.includes(gone), `hàng trên không còn ${gone}`);
}
for (const kept of ["QLPM-AI", "header-subtitle", "conn-badge",
  "firewall-badge", "kpi-online", "btn-filter-hand", "btn-filter-alert",
  "btn-settings"]) {
  assert.ok(topbar.includes(kept), `hàng trên giữ ${kept}`);
}
// Cài/Cập nhật/Hồ sơ phòng ở đầu menu Máy, đúng thứ tự.
const machineMenu = body.slice(body.indexOf('id="menu-machine"'),
  body.indexOf('id="btn-remote-hd"'));
const iInstall = machineMenu.indexOf('id="btn-install-student"');
const iUpdate = machineMenu.indexOf('id="btn-student-update"');
const iRooms = machineMenu.indexOf('id="btn-rooms"');
assert.ok(iInstall > 0 && iUpdate > iInstall && iRooms > iUpdate,
  "menu Máy: Cài, Cập nhật, Hồ sơ phòng");
assert.ok(iInstall < machineMenu.indexOf("openLaunchFleetModal"),
  "ba mục cài đặt ở đầu menu Máy");
// Điện thoại/đơn giản/chữ lớn trong Cài đặt.
const settings = body.slice(body.indexOf('id="settings-menu"'),
  body.indexOf('id="rooms-panel"'));
for (const id of ["btn-mobile-lan", "btn-simple-mode", "btn-large-text"]) {
  assert.ok(settings.includes(`id="${id}"`), `Cài đặt có ${id}`);
}

// Vừa cả phòng: mặc định tự động, chỉnh tay khi kéo cột, nút riêng.
assert.match(rulesJs, /GRID_FIT_KEY[\s\S]*?!== "manual"/);
assert.match(gridJs, /function computeFitColsFor\(rowCounts, width, height, grouped, large\)/);
assert.match(gridJs, /function fitWholeRoom\(\)/);
assert.match(gridJs, /gridAutoFit = false;[\s\S]*?GRID_FIT_KEY, "manual"/);
assert.ok(body.includes('id="btn-fit-room"'), "nút Vừa cả phòng");
assert.ok(body.includes("40 máy (4×10)"), "giữ nút 40 máy");

// Logic chọn cột (trích hàm thật, chạy với số đo 1366x768 đã đo Demo:
// vùng lưới rộng ~1338, cao ~622 sau trừ lề).
const fitSrc = gridJs.slice(gridJs.indexOf("function computeFitColsFor"),
  gridJs.indexOf("function computeFitCols("));
const computeFitColsFor = new Function(
  "GRID_COLS_MIN", "GRID_COLS_MAX", "gridCols",
  `${fitSrc}; return computeFitColsFor;`)(3, 10, 4);
assert.equal(computeFitColsFor([6, 6], 1338, 622, true, false), 6, "12 máy 2 dãy = 6 cột");
assert.equal(computeFitColsFor([8, 8, 8, 8], 1338, 622, true, false), 8, "32 máy 4 dãy = 8 cột");
assert.equal(computeFitColsFor([10, 10, 10, 10], 1338, 622, true, false), 10, "40 máy 4 dãy = 10 cột");
assert.equal(computeFitColsFor([32], 1338, 622, false, false), 8, "32 máy liền mạch = 8 cột");
assert.equal(Math.ceil(32 / computeFitColsFor([8, 8, 8, 8], 1338, 622, true, false)), 4,
  "phòng 32 máy Vừa cả phòng xếp 8 x 4");
assert.equal(computeFitColsFor([40], 1338, 622, false, false), 8, "40 máy liền mạch = 8 cột");
assert.ok(computeFitColsFor([8, 8, 8, 8], 1338, 622, true, true) >= 8,
  "chữ lớn không giảm cột gây tràn dọc");

// Nhãn trạng thái chữ + viền, máy bình thường không nhãn.
for (const label of ["Vi phạm", "Giơ tay", "Đang khóa", "Mất kết nối"]) {
  assert.ok(gridJs.includes(`"${label}"`) || gridJs.includes(label), `nhãn ${label}`);
}
assert.match(gridJs, /function cardStateLabel\(s\)/);
assert.match(css, /\.card-state-label\.state-alert \{ background: #dc2626/);
assert.match(css, /\.pc-card\.state-hand/);
assert.ok(body.includes("status-legend"), "chú thích màu ở thanh dưới");

// Ô máy gọn: không nhãn Demo từng ô, tối đa 2 biểu tượng thường trực.
assert.ok(!gridJs.includes('title="Demo · dữ liệu giả">Demo</span>'),
  "không còn nhãn Demo trên từng ô máy");
assert.match(gridJs, /items\.slice\(0, 2\)/, "chỉ 2 biểu tượng trạng thái thường trực");
assert.match(gridJs, /card-badges-extra/, "biểu tượng còn lại ở vùng phụ");
assert.match(css, /\.pc-card:hover \.card-badges-extra/);
assert.match(css, /\.pc-card\.pc-selected \.card-badges-extra/);
assert.match(css, /\.card-state-label \{[^}]*max-width: calc\(100% - 6px\)/,
  "chữ trạng thái không tràn/chồng ô");
assert.match(css, /\.card-overlay-app \{[^}]*max-width: calc\(100% - 52px\)/,
  "nhãn ứng dụng không chồng biểu tượng trạng thái");

// Số lượng rõ + lọc có trạng thái/Bỏ lọc.
assert.match(gridJs, /Đang hiện \$\{filtered\.length\}\/\$\{stations\.length\} máy/);
assert.match(gridJs, /\$\{online\.length\}\/\$\{stations\.length\} máy/);
assert.match(rulesJs, /Đang chọn \$\{selectedOnline\} máy/);
assert.ok(body.includes('id="filter-status"'), "dòng trạng thái lọc");
assert.ok(body.includes("Bỏ lọc"), "nút Bỏ lọc");
assert.match(gridJs, /function updateFilterUI/);

// Thanh lệnh chọn máy.
assert.ok(body.includes('id="selection-bar"'), "thanh lệnh chọn máy");
assert.ok(body.includes('id="selection-bar-text"'));
assert.match(rulesJs, /selection-bar[\s\S]*?Đang chọn/);

// Chế độ đơn giản + cỡ chữ lớn ghi nhớ.
assert.match(layoutJs, /SIMPLE_MODE_KEY/);
assert.match(layoutJs, /LARGE_TEXT_KEY/);
assert.match(css, /body\.simple-mode \[data-simple-hide\]/);
assert.match(css, /body\.large-text \.machine-number-big/);
assert.ok((body.match(/data-simple-hide="1"/g) || []).length >= 3,
  "Giám sát/Máy/Điều khiển HD ẩn ở chế độ đơn giản");

// Một màu xanh chủ đạo: Kiểm tra xanh đậm, không còn vàng.
assert.match(css, /\.qbtn-exam \{ background: #0f4c5c; color: #ffffff/);
assert.match(css, /\.info-chip \{/);
assert.match(css, /\.cmd-chip\.filter-on/);

// Dist đồng bộ.
for (const needle of ["btn-fit-room", "selection-bar", "filter-status",
  "btn-simple-mode", "btn-large-text", "card-state-label", "Vừa cả phòng"]) {
  assert.ok(dist.includes(needle), `dist chứa ${needle}`);
}
console.log("ui-1366-fit: OK");

// Chạy lại build Windows v1.12.6 (lần đầu lỗi bước kiểm thử trên máy build).
