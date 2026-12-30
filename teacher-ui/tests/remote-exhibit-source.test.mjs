// Kiểm thử modal Điều khiển HD né máy nguồn "Chiếu bài bạn":
//   node teacher-ui/tests/remote-exhibit-source.test.mjs
// Trích đúng helper + openRemoteModal/closeRemoteModal từ
// src/js/07-remote.js và chạy với stub tối thiểu, ghi lại mọi lệnh
// stream-mode mà modal gửi.
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, "..", "src", "js", "07-remote.js"), "utf8");

function sliceBetween(startMarker, endMarker) {
  const start = src.indexOf(startMarker);
  const end = src.indexOf(endMarker, start);
  assert(start >= 0 && end > start, `không tìm thấy đoạn ${startMarker}`);
  return src.slice(start, end);
}

const code = [
  sliceBetween("    function isBroadcastExhibitSource", "    function openRemoteModal"),
  sliceBetween("    function openRemoteModal", "    async function refreshRemoteThumb"),
  sliceBetween("    function closeRemoteModal", "    function remoteModifiers"),
].join("\n");

const calls = [];
const stations = [
  { uid: "u1", id: "MAY01", machineId: "MAY01", status: "online" },
  { uid: "u2", id: "MAY02", machineId: "MAY02", status: "online" },
];
let broadcastStatus = { active: true, source_machine_id: "MAY01" };

const harness = `
  let inspectedUid = "";
  let inspectedId = "";
  let remoteMachineId = null;
  let remoteControlActive = false;
  let remoteLastAppsHtml = "";
  let remotePollTimer = null;
  let remotePointerDown = false;
  let remoteMoveTimer = null;
  let remotePendingMove = null;
  const remoteTextKeysDown = new Set();
  const liveMode = true;
  const forceDemoPreview = false;
  let hoverHdMachineId = "";
  ${code}
  return {
    openRemoteModal, closeRemoteModal, isBroadcastExhibitSource,
    setRemoteMachineId: (v) => { remoteMachineId = v; },
    getRemoteMachineId: () => remoteMachineId,
  };
`;

const factory = new Function(
  "stations", "broadcastStatus", "postApi", "document",
  "selectOnlyStation", "closeAllPopups", "refreshOpenRemoteModal",
  "updateRemoteControlUI", "addLog", "pollSingleRemoteStation",
  harness,
);
const modalEl = {
  classList: { add() {}, remove() {}, contains: () => false },
  focus() {},
};
const api = factory(
  stations,
  broadcastStatus,
  (url) => { calls.push(url); return Promise.resolve({}); },
  { getElementById: () => modalEl },
  () => {}, () => {}, () => {}, () => {}, () => {}, () => {},
);

const streamCalls = () => calls.filter((u) => u.includes("stream-mode"));

// 1. Mở modal chính máy nguồn: không xin HD (giữ thông số chiếu).
api.openRemoteModal("u1", false);
assert.equal(api.getRemoteMachineId(), "MAY01");
assert.deepEqual(streamCalls(), [], `mở máy nguồn không gửi stream-mode: ${calls}`);

// 2. Mở modal máy khác khi máy trước là nguồn: máy trước KHÔNG tụt
// thumb, máy mới xin HD như thường.
calls.length = 0;
api.openRemoteModal("u2", false);
assert.deepEqual(streamCalls(), [
  "/api/action/stream-mode?mode=hd&targets=MAY02",
], `mở máy khác không làm nguồn tụt thumb: ${calls}`);

// 3. Đóng modal máy thường: tụt thumb như cũ.
calls.length = 0;
api.closeRemoteModal(false);
assert.deepEqual(streamCalls(), [
  "/api/action/stream-mode?mode=thumb&targets=MAY02",
]);

// 4. Đóng modal chính máy nguồn: không tụt thumb.
api.setRemoteMachineId("MAY01");
calls.length = 0;
api.closeRemoteModal(false);
assert.deepEqual(streamCalls(), [], `đóng modal nguồn không gửi thumb: ${calls}`);
assert.equal(api.getRemoteMachineId(), null);

// 5. Hết chiếu: helper tắt, máy cũ lại là máy thường.
broadcastStatus.active = false;
assert.equal(api.isBroadcastExhibitSource("MAY01"), false);
calls.length = 0;
api.openRemoteModal("u1", false);
assert.deepEqual(streamCalls(), [
  "/api/action/stream-mode?mode=hd&targets=MAY01",
]);

api.closeRemoteModal(true);
console.log("remote-exhibit-source.test.mjs: OK (modal né máy nguồn Chiếu bài bạn)");
