// Đang Live mất Server LAN: giữ lưới thật, băng đỏ dữ liệu lúc HH:MM,
// khóa nút lệnh, tự kết nối lại; Demo chỉ mở khi giáo viên tự chọn.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (rel) => readFileSync(join(root, rel), "utf8");
const roomsJs = read("teacher-ui/src/js/05-rooms-firewall.js");
const body = read("teacher-ui/src/partials/body.html");
const css = read("teacher-ui/src/styles/layout.css");

// --- Hành vi thật của handleLiveDisconnect với DOM giả tối thiểu ---
const src = roomsJs.slice(roomsJs.indexOf("function formatLiveDataTime"),
  roomsJs.indexOf("function inferAppType"));
class FakeEl {
  constructor() { this.disabled = false; this.attrs = new Map(); this.textContent = "";
    this.classList = { _s: new Set(["hidden"]),
      toggle: (c, on) => on ? this.classList._s.add(c) : this.classList._s.delete(c),
      contains: c => this.classList._s.has(c) }; }
  hasAttribute(k) { return this.attrs.has(k); }
  getAttribute(k) { return this.attrs.get(k); }
  setAttribute(k, v) { this.attrs.set(k, String(v)); }
  removeAttribute(k) { this.attrs.delete(k); }
}
const banner = new FakeEl();
const bannerText = new FakeEl();
const cmdBtn = new FakeEl();
const alreadyDisabled = new FakeEl(); alreadyDisabled.disabled = true;
const logs = [];
let reconnects = 0;
const env = new Function("document", "addLog", "closeAllPopups",
  "updateConnectionBadge", "renderGrid", "syncRowControls",
  "scheduleReconnect", "resetBroadcastStatusInactive",
  `let liveMode = true, forceDemoPreview = false, liveDisconnected = false;
   let lastLiveDataAt = new Date(2027, 0, 1, 9, 5);
   let serverInfo = { room_name: "Phòng Tin học 1" };
   let pollTimer = setInterval(() => {}, 100000);
   let stations = [{ uid: "real1", machineId: "MAY01" }];
   let rows = ["Dãy 1"];
   ${src}
   return { handleLiveDisconnect, clearLiveDisconnected, formatLiveDataTime,
     state: () => ({ liveMode, forceDemoPreview, liveDisconnected, stations, rows }) };`)(
  { body: new FakeEl(),
    getElementById: id => id === "live-disconnect-banner" ? banner
      : id === "live-disconnect-text" ? bannerText : null,
    querySelectorAll: () => [cmdBtn, alreadyDisabled] },
  (kind, msg) => logs.push([kind, msg]),
  () => {}, () => {}, () => {}, () => {},
  () => { reconnects += 1; }, () => {});
env.handleLiveDisconnect();
let st = env.state();
assert.equal(st.liveMode, true, "vẫn ở Live, không rơi xuống Demo");
assert.equal(st.forceDemoPreview, false, "không tự mở Demo");
assert.equal(st.liveDisconnected, true, "đánh dấu mất kết nối");
assert.deepEqual(st.stations, [{ uid: "real1", machineId: "MAY01" }],
  "giữ nguyên lưới máy thật gần nhất");
assert.equal(banner.classList.contains("hidden"), false, "hiện băng đỏ");
assert.equal(bannerText.textContent, "Mất kết nối, dữ liệu lúc 09:05",
  "băng đỏ ghi dữ liệu lúc HH:MM");
assert.equal(cmdBtn.disabled, true, "khóa nút lệnh");
assert.equal(reconnects, 1, "lên lịch tự kết nối lại");
env.handleLiveDisconnect();
assert.equal(logs.length, 1, "mất kết nối lặp lại không spam nhật ký");
env.clearLiveDisconnected();
assert.equal(env.state().liveDisconnected, false, "nối lại thì gỡ trạng thái mất kết nối");
assert.equal(cmdBtn.disabled, false, "nối lại mở nút lệnh như cũ");
assert.equal(alreadyDisabled.disabled, true, "nút vốn đã khóa từ trước vẫn khóa");
assert.equal(banner.classList.contains("hidden"), true, "nối lại ẩn băng đỏ");

// --- Băng cảnh báo + CSS làm mờ/khóa, Demo chỉ khi tự chọn ---
assert.ok(body.includes('id="live-disconnect-banner"'), "có băng mất kết nối");
assert.ok(body.includes("Mất kết nối, dữ liệu lúc"), "băng ghi dữ liệu lúc giờ");
assert.ok(body.includes("switchToDemoPreview()"), "nút Demo trên băng do giáo viên tự bấm");
assert.ok(css.includes("body.live-disconnected #pc-grid-root"), "làm mờ lưới thật");
assert.ok(css.includes(".live-disconnect-banner"), "băng đỏ có kiểu riêng");
assert.match(roomsJs, /explicitDemoChoice = true/, "Demo ghi dấu giáo viên tự chọn");
assert.match(roomsJs, /!manual && explicitDemoChoice && forceDemoPreview/,
  "server quay lại không tự kéo ra khỏi Demo đã tự chọn");
assert.match(roomsJs, /scheduleReconnect\(\)/, "tự kết nối lại");
assert.ok(!/function handleLiveDisconnect\(\) \{[^}]*switchToDemoPreview/.test(roomsJs),
  "mất kết nối không gọi mở Demo");
console.log("live-disconnect: OK");
