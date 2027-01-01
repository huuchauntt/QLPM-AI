// Thanh công cụ gọn + dải trạng thái ca + khóa lệnh cấm khi thi +
// mở đúng ca (kể cả khi cập nhật bị chặn) + tài liệu cài mã 4 ký tự.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (rel) => readFileSync(join(root, rel), "utf8");
const body = read("teacher-ui/src/partials/body.html");
const dist = read("teacher-ui/dist/index.html");
const examJs = read("teacher-ui/src/js/10h-exam.js");
const updateJs = read("teacher-ui/src/js/10g-update.js");

// ---------- Cấu trúc thanh công cụ ----------
const cmdStart = body.indexOf('<div class="commandbar');
const cmdEnd = body.indexOf('id="exam-guard-strip"');
assert.ok(cmdStart > 0 && cmdEnd > cmdStart, "commandbar + strip tồn tại");
const cmd = body.slice(cmdStart, cmdEnd);
const order = ['data-menu-btn="menu-monitor"', 'data-menu-btn="menu-lock"',
  'data-menu-btn="menu-files"', 'id="btn-exam-panel"',
  'data-menu-btn="menu-machine"', 'id="btn-remote-hd"',
  'id="btn-broadcast-menu"'];
let last = -1;
for (const label of order) {
  const i = cmd.indexOf(label);
  assert.ok(i > last, `thứ tự nhóm: ${label} sau mục trước`);
  last = i;
}
assert.match(cmd, /qbtn-hd/, "Điều khiển HD tách riêng, viền đậm");
assert.match(cmd, /cmd-sep-strong/, "vạch ngăn mạnh quanh Điều khiển HD");
// Bỏ trùng Khóa: mỗi lệnh khóa chỉ một vị trí trong các menu thanh
// công cụ. Thanh lệnh chọn máy (ngữ cảnh, chỉ hiện khi đã chọn máy)
// có nút Khóa riêng theo phạm vi đã chọn nên loại khỏi phép đếm này.
const cmdMenus = cmd.slice(0, cmd.indexOf('<div id="selection-bar"'));
assert.ok(cmd.includes('id="selection-bar"'), "thanh lệnh chọn máy tồn tại");
for (const action of ["applyAction('lock')", "setClassroomRule('internet_lock', true)",
  "setUsbLock(true)", "focusRulesPanel()"]) {
  assert.equal(cmdMenus.split(action).length - 1, 1, `${action} chỉ một vị trí trong menu`);
}
for (const gone of ['id="menu-control"', 'id="menu-rules"', 'id="menu-send"',
  'id="menu-attendance"', 'id="menu-power"', "Khóa PM & nội dung"]) {
  assert.ok(!body.includes(gone), `không còn ${gone}`);
}
// Cập nhật máy HS ngay sau Cài máy HS trong menu Máy, không trùng trong Cài đặt.
const installI = body.indexOf('id="btn-install-student"');
const updateI = body.indexOf('id="btn-student-update"');
const roomsI = body.indexOf('id="btn-rooms"');
assert.ok(installI > 0 && updateI > installI && roomsI > updateI,
  "Cập nhật máy HS nằm ngay sau Cài máy HS trong menu Máy");
const settings = body.slice(body.indexOf('id="settings-menu"'),
  body.indexOf('id="broadcast-live-bar"'));
assert.ok(!settings.includes("openUpdatePanel"), "Cài đặt không trùng Cập nhật máy HS");
assert.ok(!settings.includes("openPairingPanel"), "Cài đặt không trùng Cài máy HS");
// Dải ca ngoài panel Kiểm tra (panel nằm trước commandbar trong DOM).
assert.ok(body.indexOf('id="exam-panel"') < cmdStart, "panel Kiểm tra riêng");
assert.ok(cmdEnd > cmdStart, "dải ca sau thanh công cụ, ngoài panel");
// Lệnh cấm gắn data-exam-guard; mở khóa/xem HD/nhắn tin không gắn.
assert.ok((body.match(/data-exam-guard="1"/g) || []).length >= 25,
  "lệnh cấm được gắn data-exam-guard");
assert.match(body, /data-exam-guard="1"[^>]*applyAction\('lock'\)/);
assert.doesNotMatch(body, /data-exam-guard="1"[^>]*applyAction\('unlock'\)/);
assert.doesNotMatch(body, /data-exam-guard="1"[^>]*openRemoteModal\(null, false\)/);
// Bảng cập nhật có khung ca chặn + id nút thử lại.
assert.match(body, /id="update-exam-blocker"/);
assert.match(body, /id="update-retry"/);
// Dist đồng bộ.
for (const needle of ["exam-guard-strip", "Khóa/Chặn", "btn-student-update",
  "update-exam-blocker", "Mở đúng ca"]) {
  assert.ok(dist.includes(needle), `dist chứa ${needle}`);
}

// ---------- Harness logic guard ----------
const guardSrc = examJs.slice(
  examJs.indexOf("    // ---------- Dải trạng thái ca"),
  examJs.indexOf("    function examSummaryRows()"));
assert.ok(guardSrc.includes("applyExamGuardUI"), "trích được khối guard");

function makeEl() {
  const classes = new Set();
  return {
    disabled: false, title: "", innerHTML: "", dataset: {}, attrs: {},
    classList: {
      add: (c) => classes.add(c), remove: (c) => classes.delete(c),
      contains: (c) => classes.has(c),
      toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)),
    },
    setAttribute(k, v) { this.attrs[k] = v; },
    removeAttribute(k) { delete this.attrs[k]; },
    addEventListener() {},
  };
}

function makeWorld() {
  const strip = makeEl(); strip.classList.add("hidden");
  const guardBtn = makeEl(); guardBtn.dataset.baseTitle = "Khóa màn hình";
  const hdBtn = makeEl();
  const calls = { select: [], toggle: 0, tab: [], room: [], api: [] };
  const world = {
    strip, guardBtn, hdBtn, calls,
    examState: { session: null, sessions: [] },
    liveMode: true, forceDemoPreview: false,
    serverInfo: { room_name: "Phòng Tin 1" },
    stations: [
      { machineId: "MAY01", online: true },
      { machineId: "MAY02", online: true },
      { machineId: "MAY03", online: true },
    ],
    selectedUids: new Set(), selectAllExplicit: false,
    roomsState: [{ id: "r2", name: "Phòng Tin 2", active: false }],
    remoteControlActive: false, inspectedUid: null,
  };
  const documentStub = {
    getElementById: (id) => (id === "exam-guard-strip" ? strip
      : id === "btn-remote-hd" ? hdBtn : null),
    querySelectorAll: (sel) => (sel === "[data-exam-guard]" ? [guardBtn] : []),
  };
  const fn = new Function(
    "document", "examState", "liveMode", "forceDemoPreview", "examIsDemo", "serverInfo",
    "stations", "selectedUids", "selectAllExplicit", "roomsState",
    "escapeHtml", "icon", "examClock", "addLog", "examApi",
    "examPanelIsOpen", "toggleExamPanel", "loadExamStatus",
    "loadExamSessions", "loadExamEssayList", "loadExamPracticalList",
    "examSwitchTab", "showNoticeModal", "loadRooms", "selectRoomProfile",
    "renderRulesPanel", "updateUsbStatus", "updateFilesPanel",
    "setRemoteControl", "updateSelectionUI",
    `"use strict"; let remoteControlActive=false, inspectedUid=null;
     ${guardSrc}
     return { applyExamGuardUI, renderExamGuardStrip, openExamBlockerSession,
       examGuardScope, setSessions:(s,a)=>{examGuardSessions=s;examGuardActiveSession=a;},
       getRemote:()=>remoteControlActive, setRemote:(v)=>{remoteControlActive=v;} };`);
  world.api = fn(
    documentStub, world.examState, true, false, () => false, world.serverInfo,
    world.stations, world.selectedUids, false, world.roomsState,
    (s) => String(s ?? ""), () => "", (s) => `${Math.floor(s / 60)} phút`,
    () => {},
    async (path, opts) => { calls.api.push([path, opts]); return { ok: true }; },
    () => false,
    () => { calls.toggle += 1; },
    async () => {}, async () => {}, async () => {}, async () => {},
    (tab) => calls.tab.push(tab),
    () => {},
    async () => {},
    async (room) => { calls.room.push(room.name); room.active = true; world.serverInfo.room_name = room.name; },
    () => {}, () => {}, () => {},
    (v) => { world.remoteControlActive = v; },
    () => {});
  return world;
}

const running = { id: "ca1", title: "Kiểm tra 15 phút", class_name: "7A9",
  room_name: "Phòng Tin 1", state: "running", lobby_open: false,
  ends_unix: Math.floor(Date.now() / 1000) + 600, roster_count: 3,
  submitted: 1, absent: 0, exempt: 0, active: true };
const activeSession = { id: "ca1", state: "running", lobby_open: false,
  students: [
    { machine_id: "MAY01", attendance_status: "present", submitted: false },
    { machine_id: "MAY02", attendance_status: "present", submitted: true },
  ] };

// Cả phòng: làm mờ, vẫn bấm được (máy chủ tự bỏ qua máy thi).
{
  const w = makeWorld();
  w.api.setSessions([running], activeSession);
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "caution");
  assert.equal(w.guardBtn.disabled, false);
  assert.ok(w.guardBtn.classList.contains("exam-guard-caution"));
  assert.match(w.guardBtn.title, /bỏ qua máy thuộc ca/);
  // Dải ca hiện lớp/trạng thái/đã nộp + nút mở đúng ca.
  w.api.renderExamGuardStrip();
  assert.ok(!w.strip.classList.contains("hidden"));
  assert.match(w.strip.innerHTML, /7A9/);
  assert.match(w.strip.innerHTML, /Đang làm bài/);
  assert.match(w.strip.innerHTML, /đã nộp 1\/3/);
  assert.match(w.strip.innerHTML, /Mở đúng ca/);
  assert.match(w.strip.innerHTML, /data-exam-open-session="ca1"/);
}
// Chọn riêng máy thuộc ca chưa nộp: khóa thật. Máy ngoài ca/đã nộp: dùng được.
{
  const w = makeWorld();
  w.api.setSessions([running], activeSession);
  w.stations[0].uid = "u1"; w.stations[1].uid = "u2"; w.stations[2].uid = "u3";
  w.selectedUids.add("u1");
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "blocked");
  assert.equal(w.guardBtn.disabled, true);
  assert.equal(w.guardBtn.attrs["aria-disabled"], "true");
  assert.match(w.guardBtn.title, /\(MAY01\) thuộc ca kiểm tra lớp 7A9/);
  w.selectedUids.clear(); w.selectedUids.add("u3");
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "none");
  assert.equal(w.guardBtn.disabled, false);
  w.selectedUids.clear(); w.selectedUids.add("u2");
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "none", "đã nộp đủ thì hết chặn");
}
// Phòng chờ đang mở: mọi máy trực tuyến của phòng được bảo vệ.
{
  const w = makeWorld();
  const waiting = { ...running, state: "waiting", lobby_open: true, submitted: 0 };
  w.api.setSessions([waiting], { ...activeSession, state: "waiting", lobby_open: true });
  w.stations[2].uid = "u3"; w.selectedUids.add("u3");
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "blocked");
}
// Chờ chưa mở phòng chờ + đã kết thúc: không chặn; finished ẩn khỏi dải.
{
  const w = makeWorld();
  w.api.setSessions([{ ...running, state: "waiting", lobby_open: false }], null);
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "none");
  w.api.renderExamGuardStrip();
  assert.match(w.strip.innerHTML, /Chờ mở ca/);
  w.api.setSessions([{ ...running, state: "finished" }], null);
  w.api.renderExamGuardStrip();
  assert.ok(w.strip.classList.contains("hidden"));
}
// Ca lưu riêng chưa thu xong (không rõ mã máy): chọn riêng thì khóa thận trọng.
{
  const w = makeWorld();
  const archived = { ...running, id: "ca-cu", state: "expired", active: false, submitted: 1 };
  w.api.setSessions([archived], null);
  w.stations[2].uid = "u3"; w.selectedUids.add("u3");
  w.api.applyExamGuardUI();
  assert.equal(w.api.examGuardScope().mode, "blocked");
  assert.match(w.guardBtn.title, /chưa rõ máy đã chọn có thuộc ca/);
}
// Mở đúng ca lưu riêng: chọn đúng session_id rồi mở tab Tổ chức & Thu bài.
{
  const w = makeWorld();
  await w.api.openExamBlockerSession({
    session_id: "ca-cu", class_name: "8A1", room_name: "Phòng Tin 1",
    state: "expired", open_action: "select_session" });
  assert.deepEqual(w.calls.api[0][0], "/api/exam/session-select");
  assert.equal(w.calls.api[0][1].session_id, "ca-cu");
  assert.equal(w.calls.api[0][1].start_waiting, false);
  assert.equal(w.calls.toggle, 1);
  assert.deepEqual(w.calls.tab, ["organize"]);
}
// Mở đúng ca phòng khác: chuyển phòng trước rồi mới mở.
{
  const w = makeWorld();
  await w.api.openExamBlockerSession({
    session_id: "ca2", class_name: "9A2", room_name: "Phòng Tin 2",
    state: "running", open_action: "switch_room_then_open_session" });
  assert.deepEqual(w.calls.room, ["Phòng Tin 2"]);
  assert.equal(w.calls.toggle, 1);
  assert.deepEqual(w.calls.tab, ["organize"]);
}

// ---------- Cập nhật bị chặn: banner + nút mở đúng ca + khóa nút ----------
{
  const seg = updateJs.slice(
    updateJs.indexOf("    // Ca kiểm tra đang chặn cập nhật"),
    updateJs.indexOf("    function renderUpdatePackage"));
  const box = makeEl(); box.classList.add("hidden");
  const startBtn = makeEl(); const retryBtn = makeEl();
  const opened = [];
  const fn = new Function("document", "escapeHtml", "openExamBlockerSession",
    `"use strict"; let updateExamBlocker=null; ${seg}
     return { renderUpdateExamBlocker, openUpdateExamBlockerSession,
       get:()=>updateExamBlocker };`);
  const api = fn(
    { getElementById: (id) => ({ "update-exam-blocker": box,
      "update-start": startBtn, "update-retry": retryBtn })[id] || null },
    (s) => String(s ?? ""), (b) => opened.push(b.session_id));
  api.renderUpdateExamBlocker({ session_id: "ca1", class_name: "7A9",
    room_name: "Phòng Tin 1", state_label: "đang làm bài", uncollected_count: 5,
    open_action: "open_active_session" });
  assert.ok(!box.classList.contains("hidden"));
  assert.match(box.innerHTML, /Chưa cập nhật được/);
  assert.match(box.innerHTML, /còn 5 học sinh chưa thu đủ bài/);
  assert.match(box.innerHTML, /Mở đúng ca lớp 7A9/);
  assert.equal(startBtn.disabled, true);
  assert.equal(retryBtn.disabled, true);
  api.openUpdateExamBlockerSession();
  assert.deepEqual(opened, ["ca1"]);
  api.renderUpdateExamBlocker(null);
  assert.ok(box.classList.contains("hidden"));
  assert.equal(retryBtn.disabled, false);
}
assert.match(updateJs, /startBtn\.disabled = demo \|\| !ready \|\| active \|\| !!updateExamBlocker/);
assert.match(updateJs, /err\.examBlocker/);

// postApi giữ exam_blocker + báo máy bị bỏ qua.
const roomsJs = read("teacher-ui/src/js/05-rooms-firewall.js");
assert.match(roomsJs, /err\.examBlocker = data\.exam_blocker/);
assert.match(roomsJs, /skipped_exam/);

// ---------- Tài liệu cài mã 4 ký tự, bỏ mâu thuẫn cũ ----------
const huongDan = read("docs/HUONG_DAN_CAI_DAT_VA_SU_DUNG.md");
const readme = read("README.md");
const buildWin = read("BUILD_WINDOWS.md");
for (const [name, doc] of [["hướng dẫn", huongDan], ["README", readme],
  ["BUILD_WINDOWS", buildWin]]) {
  assert.match(doc, /room_name=<tên phòng/, `${name}: params room_name`);
  assert.match(doc, /room=<mã phòng đúng 4 ký tự>/, `${name}: params mã 4 ký tự`);
  assert.match(doc, /QLPM-AI-Student-v<phiên bản>\.msi/, `${name}: MSI theo phiên bản`);
  assert.doesNotMatch(doc, /QLPM-AI-Student-v1\.(1\.1|2\.0)\.msi/,
    `${name}: không còn MSI phiên bản cũ ở hướng dẫn hiện tại`);
}
assert.doesNotMatch(readme, /ít nhất 8 ký tự/);
assert.match(huongDan, /Máy > Cài máy HS.*Cập nhật máy HS.*ngay dưới trong cùng menu Máy/s);
assert.match(huongDan, /Giám sát · Khóa\/Chặn · Gửi\/Thu · Kiểm tra · Máy/);
assert.match(huongDan, /dải trạng thái ca/);
assert.match(huongDan, /Mở đúng ca lớp/);
assert.doesNotMatch(huongDan, /Cài đặt > Cập nhật máy HS/);
assert.doesNotMatch(huongDan, /Cài đặt > Mật khẩu GV/);

console.log("exam-guard-toolbar: OK");
