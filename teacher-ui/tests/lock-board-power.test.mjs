// Bảng trạng thái khóa (tạm thời vs mặc định) + mở khóa tạm thời +
// nhắc rời phòng + Khởi động lại/Tắt máy mờ kèm lí do khi chưa chọn.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (rel) => readFileSync(join(root, rel), "utf8");
const body = read("teacher-ui/src/partials/body.html");
const dist = read("teacher-ui/dist/index.html");
const rulesJs = read("teacher-ui/src/js/04-comms-rules.js");
const roomsJs = read("teacher-ui/src/js/05-rooms-firewall.js");
const actionsJs = read("teacher-ui/src/js/08-actions-files.js");
const dialogsJs = read("teacher-ui/src/js/10-dialogs.js");
const ctxJs = read("teacher-ui/src/js/10e-context-menu.js");
const examJs = read("teacher-ui/src/js/10h-exam.js");
const winUi = read("crates/teacher-core/src/win_ui.rs");
const dispatchRs = read("crates/teacher-core/src/lan_server/dispatch.rs");

// ---------- Cấu trúc: bảng khóa một chỗ, bỏ dòng trùng ----------
for (const id of ["lock-status-board", "lock-board-screen",
  "lock-board-internet", "lock-board-usb", "lock-board-software",
  "lock-board-note", "btn-unlock-temporary"]) {
  assert.ok(body.includes(`id="${id}"`), `body có ${id}`);
  assert.ok(dist.includes(`id="${id}"`), `dist có ${id}`);
}
for (const gone of ["internet-lock-status", "usb-lock-status",
  "rules-ribbon-status"]) {
  assert.ok(!body.includes(gone), `không còn dòng trùng ${gone}`);
}
assert.match(body, /id="btn-unlock-temporary" data-exam-guard="1"/,
  "mở khóa tạm thời gắn guard ca thi");
assert.match(body, /Phần mềm\/nội dung · mặc định khóa/);
assert.match(body, /Không mở SafeGuard/);
// Khởi động lại cạnh Tắt máy trong menu Máy, mờ sẵn + gợi ý lí do.
const machineMenu = body.slice(body.indexOf('id="menu-machine"'),
  body.indexOf('id="btn-remote-hd"'));
const restartI = machineMenu.indexOf('id="btn-power-restart"');
const offI = machineMenu.indexOf('id="btn-power-off"');
const hintI = machineMenu.indexOf('id="power-selection-hint"');
assert.ok(restartI > 0 && offI > restartI && hintI > offI,
  "Khởi động lại ngay trước Tắt máy, gợi ý ngay dưới");
assert.match(machineMenu, /id="btn-power-restart" data-exam-guard="1"[^>]*disabled/);
assert.match(machineMenu, /id="btn-power-off" data-exam-guard="1"[^>]*disabled/);
assert.match(machineMenu, /Chọn ít nhất 1 máy trên lưới \(hoặc Chọn tất cả\)/);
assert.match(body, /id="mobile-btn-power-restart"[^>]*data-power-action="restart" disabled/);
assert.match(body, /id="mobile-btn-power-off"[^>]*data-power-action="shutdown" disabled/);
assert.match(body, /id="mobile-power-selection-hint"/);
assert.match(ctxJs, /label: "Khởi động lại"[\s\S]*?applyAction\("power_restart"\)/);
assert.match(actionsJs, /mode=\$\{restart \? "restart" : "shutdown"\}/);
assert.match(actionsJs, /Bài làm chưa lưu trên các máy này có thể bị mất/);
// Nhắc rời phòng gắn ở chuyển/xóa/sửa phòng đang dùng; Thoát ở khay.
assert.match(roomsJs, /confirmLeaveRoomWithLocks\(\{\s*title: `Chuyển sang phòng/);
assert.match(roomsJs, /confirmLeaveRoomWithLocks\(\{\s*title: `Xóa hồ sơ phòng/);
assert.match(roomsJs, /confirmLeaveRoomWithLocks\(\{\s*title: `Sửa phòng đang dùng/);
assert.match(winUi, /MB_YESNOCANCEL/);
assert.match(winUi, /unlock_and_restore/);
assert.match(dispatchRs, /internet_lock|Some\(false\)/);
assert.match(rulesJs, /\/api\/action\/rules\?internet_lock=false&/);
assert.match(rulesJs, /\/api\/action\/rules\?\$\{key\}=\$\{!!enabled\}&/,
  "khóa/mở từng mục gửi cập nhật từng phần, không ghi đè mục còn lại");
assert.doesNotMatch(rulesJs, /internet_lock=\$\{next\.internet_lock\}/);
assert.doesNotMatch(rulesJs.slice(rulesJs.indexOf("async function unlockTemporaryLocks"),
  rulesJs.indexOf("async function confirmLeaveRoomWithLocks")),
  /app_lock=false|sensitive_keywords=false|coccoc_lock=false/,
  "mở khóa tạm thời không bao giờ gửi mở khóa mặc định");
// Guard ca thi xong phải gộp lại lí do mờ của bảng/nút nguồn.
assert.match(examJs, /renderLockStatusBoard\(\);[\s\S]{0,120}updatePowerButtons\(\)/);

// ---------- Harness logic bảng khóa + nút nguồn ----------
function makeEl() {
  const classes = new Set();
  return {
    disabled: false, title: "", textContent: "", innerHTML: "",
    dataset: {}, style: {}, attrs: {},
    classList: {
      add: (c) => classes.add(c), remove: (c) => classes.delete(c),
      contains: (c) => classes.has(c),
      toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)),
    },
    setAttribute(k, v) { this.attrs[k] = v; },
    removeAttribute(k) { delete this.attrs[k]; },
    focus() {},
  };
}

const lockSeg = rulesJs.slice(rulesJs.indexOf("    // ---- Bảng trạng thái khóa"));
assert.ok(lockSeg.includes("function summarizeLocks"), "trích được khối bảng khóa");
const powerSeg = actionsJs.slice(
  actionsJs.indexOf("    // Tắt máy/Khởi động lại bắt buộc"),
  actionsJs.indexOf("    async function applyAction"));
assert.ok(powerSeg.includes("function updatePowerButtons"), "trích được nút nguồn");

function station(uid, patch = {}) {
  return {
    uid, machineId: uid.toUpperCase(), status: "online",
    locked: false, blank: false, usb_locked: false, usb_lock_error: "",
    rules: { internet_lock: false, app_lock: true,
      sensitive_keywords: true, coccoc_lock: true },
    ...patch,
  };
}

function makeWorld() {
  const els = new Map();
  const el = (id) => {
    if (!els.has(id)) els.set(id, makeEl());
    return els.get(id);
  };
  const powerBtns = ["restart", "shutdown"].map((action) => {
    const btn = makeEl();
    btn.dataset.powerAction = action;
    return btn;
  });
  const world = {
    els, el, powerBtns,
    stations: [], selectedUids: new Set(),
    calls: { api: [], log: [], confirm: [], notice: [] },
    confirmChoice: true,
    apiResponder: async () => ({ sent: 1 }),
  };
  const documentStub = {
    getElementById: (id) => el(id),
    querySelectorAll: (sel) => (sel === "[data-power-action]" ? powerBtns : []),
  };
  const fn = new Function(
    "document", "stations", "selectedUids", "ensureStationSignals",
    "ruleValueOf", "DEFAULT_LOCKED_RULE_KEYS", "CLASS_RULE_SHORT_LABELS",
    "addLog", "renderGrid",
    `"use strict";
     let selectAllExplicit = false;
     let liveMode = true, forceDemoPreview = false;
     let classroomRulesBusy = false, usbBusy = false;
     let examScope = { mode: "none" };
     let postApiImpl = async () => ({ sent: 1 });
     let confirmImpl = async () => true;
     let noticeImpl = async () => {};
     const examGuardScope = () => examScope;
     const postApi = (path) => postApiImpl(path);
     const showConfirmModal = (opts) => confirmImpl(opts);
     const showNoticeModal = (opts) => noticeImpl(opts);
     ${lockSeg}
     ${powerSeg}
     return { summarizeLocks, renderLockStatusBoard, unlockTemporaryLocks,
       confirmLeaveRoomWithLocks, updatePowerButtons,
       setSelectAll: (v) => { selectAllExplicit = v; },
       setExamScope: (v) => { examScope = v; },
       setPostApi: (f) => { postApiImpl = f; },
       setConfirm: (f) => { confirmImpl = f; },
       setNotice: (f) => { noticeImpl = f; } };`);
  world.api = fn(
    documentStub, world.stations, world.selectedUids,
    (s) => s,
    (s, key) => (s.rules && key in s.rules ? s.rules[key] : null),
    ["app_lock", "sensitive_keywords", "coccoc_lock"],
    { app_lock: "SafeGuard", sensitive_keywords: "Chặn từ khóa nhạy cảm",
      coccoc_lock: "Cốc Cốc khóa nền" },
    (kind, msg) => world.calls.log.push([kind, msg]),
    () => {});
  world.api.setPostApi(async (path) => {
    world.calls.api.push(path);
    return world.apiResponder(path);
  });
  world.api.setConfirm(async (opts) => {
    world.calls.confirm.push(opts);
    return world.confirmChoice;
  });
  world.api.setNotice(async (opts) => { world.calls.notice.push(opts); });
  return world;
}

// Đếm đúng: tạm thời (màn hình/Internet/USB) tách khỏi mặc định;
// chưa rõ không coi là mở; mặc định đang mở tạm thời bị báo riêng.
{
  const w = makeWorld();
  w.stations.push(
    station("may01", { locked: true,
      rules: { internet_lock: true, app_lock: true,
        sensitive_keywords: true, coccoc_lock: true } }),
    station("may02", { usb_locked: true,
      rules: { internet_lock: false, app_lock: false,
        sensitive_keywords: true, coccoc_lock: true } }),
    station("may03", { usb_locked: null,
      rules: { internet_lock: null, app_lock: true,
        sensitive_keywords: null, coccoc_lock: true } }),
    station("may04", { status: "offline", locked: true }),
  );
  const sum = w.api.summarizeLocks(w.stations);
  assert.equal(sum.total, 3, "chỉ đếm máy trực tuyến");
  assert.equal(sum.screen, 1);
  assert.equal(sum.internetOn, 1);
  assert.equal(sum.internetReported, 2);
  assert.equal(sum.usbOn, 1);
  assert.equal(sum.usbReported, 2);
  assert.equal(sum.temporaryMachines, 2);
  assert.equal(sum.defaultOpenedMachines, 1);
  assert.equal(sum.defaults.app_lock.on, 2);
  assert.equal(sum.defaults.sensitive_keywords.reported, 2);

  w.api.renderLockStatusBoard();
  assert.equal(w.el("lock-board-screen").textContent, "1/3 máy");
  assert.match(w.el("lock-board-internet").textContent, /1\/2 máy đã báo · chưa rõ 1/);
  assert.match(w.el("lock-board-software").textContent, /SafeGuard 2\/3/);
  assert.match(w.el("lock-board-note").textContent, /Khóa mặc định an toàn đang mở tạm thời/);
  assert.match(w.el("lock-board-note").textContent, /không mở thêm các mục này/);
  assert.equal(w.el("btn-unlock-temporary").disabled, false);
  assert.match(w.el("btn-unlock-temporary-label").textContent,
    /Mở khóa tạm thời \(2 máy cả phòng\)/);

  // Phạm vi máy đã chọn: bảng đếm đúng phạm vi, nhắc cả phòng còn lại.
  w.selectedUids.add("may03");
  w.api.renderLockStatusBoard();
  assert.match(w.el("lock-board-scope").textContent, /Máy đã chọn · 1 máy/);
  assert.equal(w.el("btn-unlock-temporary").disabled, true,
    "phạm vi đã chọn không còn khóa tạm thời thì mờ");
  assert.match(w.el("btn-unlock-temporary").title, /Không còn khóa tạm thời/);
}

// Mở khóa tạm thời: chỉ màn hình/Internet/USB, Internet gửi từng
// phần nên SafeGuard từng máy giữ nguyên (kể cả máy đang mở tạm thời).
{
  const w = makeWorld();
  const a = station("may01", { locked: true, usb_locked: true,
    rules: { internet_lock: true, app_lock: false,
      sensitive_keywords: true, coccoc_lock: true } });
  const b = station("may02", {
    rules: { internet_lock: true, app_lock: true,
      sensitive_keywords: true, coccoc_lock: false } });
  w.stations.push(a, b);
  const result = await w.api.unlockTemporaryLocks();
  assert.equal(result.ok, true);
  assert.deepEqual(w.calls.api, [
    "/api/action/unlock?targets=all",
    "/api/action/rules?internet_lock=false&targets=all",
    "/api/action/usb-lock?locked=false&targets=all",
  ]);
  assert.equal(a.locked, false);
  assert.equal(a.rules.internet_lock, false);
  assert.equal(a.rules.app_lock, false, "không tự khóa/mở mặc định khi chỉ mở tạm thời");
  assert.equal(b.rules.coccoc_lock, false, "mặc định máy khác giữ nguyên");
  assert.equal(a.usb_locked, true, "USB chờ máy học sinh báo lại, không tự đánh dấu đã mở");
}

// Phạm vi đã chọn gửi đúng mã máy đã chọn; máy thuộc ca bị bỏ qua thì
// báo chưa xong và giữ nguyên trạng thái máy đó.
{
  const w = makeWorld();
  const a = station("may01", {
    rules: { internet_lock: true, app_lock: true,
      sensitive_keywords: true, coccoc_lock: true } });
  const b = station("may02", {
    rules: { internet_lock: true, app_lock: true,
      sensitive_keywords: true, coccoc_lock: true } });
  w.stations.push(a, b);
  w.selectedUids.add("may01");
  w.apiResponder = async () => ({ sent: 0, skipped_exam: 1,
    skipped_machine_ids: ["MAY01"], message: "Bỏ qua máy thuộc ca" });
  const result = await w.api.unlockTemporaryLocks();
  assert.equal(result.ok, false);
  assert.deepEqual(result.skipped, ["MAY01"]);
  assert.deepEqual(w.calls.api,
    ["/api/action/rules?internet_lock=false&targets=MAY01"]);
  assert.equal(a.rules.internet_lock, true, "máy thuộc ca giữ nguyên khóa Internet");
  assert.equal(b.rules.internet_lock, true, "máy ngoài phạm vi không bị chạm");
}

// Nhắc rời phòng: không lệch thì không nhắc; giữ nguyên/ở lại/mở rồi
// rời; mở chưa hết (ca thi) thì ở lại kèm thông báo.
{
  const w = makeWorld();
  w.stations.push(station("may01"));
  assert.equal(await w.api.confirmLeaveRoomWithLocks(
    { title: "Chuyển phòng", verb: "chuyển phòng" }), "none");
  assert.equal(w.calls.confirm.length, 0);

  w.stations[0].locked = true;
  w.stations[0].rules.app_lock = false;
  w.confirmChoice = true;
  assert.equal(await w.api.confirmLeaveRoomWithLocks(
    { title: "Chuyển phòng", verb: "chuyển phòng" }), "keep");
  assert.match(w.calls.confirm[0].extraText, /Mở tạm thời \+ khóa lại mặc định rồi chuyển phòng/);
  assert.equal(w.calls.confirm[0].confirmText, "Giữ nguyên và chuyển phòng");
  assert.equal(w.calls.api.length, 0, "giữ nguyên thì không gửi lệnh mở");

  w.confirmChoice = false;
  assert.equal(await w.api.confirmLeaveRoomWithLocks(
    { title: "Chuyển phòng", verb: "chuyển phòng" }), "stay");

  w.confirmChoice = "extra";
  assert.equal(await w.api.confirmLeaveRoomWithLocks(
    { title: "Chuyển phòng", verb: "chuyển phòng" }), "unlock");
  assert.deepEqual(w.calls.api, [
    "/api/action/unlock?targets=all",
    "/api/action/rules?app_lock=true&sensitive_keywords=true&coccoc_lock=true&targets=all",
  ], "mở tạm thời + khóa lại mặc định, không mở mặc định");
  assert.equal(w.stations[0].rules.app_lock, true);

  w.stations[0].rules.internet_lock = true;
  w.apiResponder = async () => ({ sent: 0, skipped_exam: 1,
    skipped_machine_ids: ["MAY01"] });
  assert.equal(await w.api.confirmLeaveRoomWithLocks(
    { title: "Chuyển phòng", verb: "chuyển phòng" }), "stay",
    "mở chưa hết thì không rời phòng theo lựa chọn mở");
  assert.equal(w.calls.notice.length, 1);
  assert.match(w.calls.notice[0].message, /Giữ nguyên/);
}

// Nút nguồn: chưa chọn mờ + lí do; chọn máy trực tuyến mở; máy đã
// chọn ngoại tuyến/ca thi mờ kèm lí do riêng.
{
  const w = makeWorld();
  w.stations.push(station("may01"), station("may02", { status: "offline" }));
  w.api.updatePowerButtons();
  assert.ok(w.powerBtns.every((b) => b.disabled), "chưa chọn: cả hai nút mờ");
  assert.match(w.powerBtns[0].title, /Chọn ít nhất 1 máy/);
  assert.match(w.el("power-selection-hint").textContent, /không áp dụng mặc định cho cả phòng/);
  assert.match(w.el("mobile-power-selection-hint").textContent, /Chọn ít nhất 1 máy/);

  w.selectedUids.add("may01");
  w.api.updatePowerButtons();
  assert.ok(w.powerBtns.every((b) => !b.disabled), "đã chọn máy trực tuyến: mở nút");
  assert.match(w.powerBtns[0].title, /Khởi động lại từ xa 1 máy đã chọn sau 10 giây/);
  assert.match(w.el("power-selection-hint").textContent, /bài chưa lưu có thể mất/);

  w.selectedUids.clear(); w.selectedUids.add("may02");
  w.api.updatePowerButtons();
  assert.ok(w.powerBtns.every((b) => b.disabled));
  assert.match(w.powerBtns[1].title, /đang ngoại tuyến/);

  w.selectedUids.clear(); w.selectedUids.add("may01");
  w.api.setExamScope({ mode: "blocked", reason: "máy đã chọn thuộc ca kiểm tra lớp 7A9 chưa thu đủ bài." });
  w.api.updatePowerButtons();
  assert.ok(w.powerBtns.every((b) => b.disabled), "máy thuộc ca: nút nguồn mờ");
  assert.match(w.powerBtns[0].title, /thuộc ca kiểm tra lớp 7A9/);
}

// Hộp thoại 3 lựa chọn: extra chỉ hiện khi được yêu cầu, resolve
// đúng "extra"; hộp xác nhận thường vẫn ẩn nút thứ ba.
{
  const els = new Map();
  const el = (id) => {
    if (!els.has(id)) els.set(id, makeEl());
    return els.get(id);
  };
  const documentStub = { getElementById: el, activeElement: null };
  const fn = new Function("document",
    `"use strict"; ${dialogsJs}
     return { showConfirmModal, resolveDialogModal };`);
  const api = fn(documentStub);
  const pending = api.showConfirmModal({
    title: "Chuyển phòng", message: "Còn khóa tạm thời",
    extraText: "Mở khóa tạm thời rồi chuyển phòng",
    confirmText: "Giữ nguyên và chuyển phòng", cancelText: "Ở lại",
  });
  assert.equal(el("qlpm-dialog-extra").style.display, "");
  assert.equal(el("qlpm-dialog-extra").textContent,
    "Mở khóa tạm thời rồi chuyển phòng");
  api.resolveDialogModal("extra");
  assert.equal(await pending, "extra");

  const plain = api.showConfirmModal({ title: "Xác nhận", message: "Thường" });
  assert.equal(el("qlpm-dialog-extra").style.display, "none");
  api.resolveDialogModal(true);
  assert.equal(await plain, true);
}

console.log("lock-board-power: OK");
