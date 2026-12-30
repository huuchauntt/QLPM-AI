// Kiểm thử nhập .docx (ảnh đầu trang/chân trang/hộp văn bản) bằng Node:
//   node teacher-ui/tests/exam-docx-import.test.mjs
// Trích đúng các hàm nhập Word từ src/js/10h-exam.js và chạy với một
// DOMParser tối thiểu (Node không có DOMParser), không cần thư viện.
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, "..", "src", "js", "10h-exam.js"), "utf8");

function sliceBetween(startMarker, endMarker) {
  const start = src.indexOf(startMarker);
  const end = src.indexOf(endMarker, start);
  assert(start >= 0 && end > start, `không tìm thấy đoạn ${startMarker}`);
  return src.slice(start, end);
}

// --- DOM tối thiểu đủ cho các hàm nhập Word ---
class El {
  constructor(name, attrs) {
    this.name = name;
    this.localName = name.includes(":") ? name.split(":").pop() : name;
    this.attributes = attrs.map(([n, v]) => ({
      name: n,
      localName: n.includes(":") ? n.split(":").pop() : n,
      value: v,
    }));
    this.children = [];
    this.parentNode = null;
    this.ownText = "";
  }
  get textContent() {
    return this.ownText + this.children.map((c) => c.textContent).join("");
  }
  getAttribute(name) {
    const attr = this.attributes.find((a) => a.name === name);
    return attr ? attr.value : null;
  }
  getElementsByTagName(tag) {
    const out = [];
    const walk = (el) => {
      for (const child of el.children) {
        if (tag === "*" || child.name === tag) out.push(child);
        walk(child);
      }
    };
    walk(this);
    return out;
  }
}
function decodeEntities(s) {
  return s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'").replace(/&amp;/g, "&");
}
class DOMParser {
  parseFromString(xml) {
    const root = new El("#root", []);
    const stack = [root];
    const re = /<(\/?)([A-Za-z_][\w:.-]*)((?:\s+[\w:.-]+="[^"]*")*)\s*(\/?)>|([^<]+)/g;
    let m;
    while ((m = re.exec(xml)) !== null) {
      if (m[5] !== undefined) {
        stack[stack.length - 1].ownText += decodeEntities(m[5]);
        continue;
      }
      const [, closing, name, attrText, selfClose] = m;
      if (closing) { stack.pop(); continue; }
      const attrs = [...attrText.matchAll(/([\w:.-]+)="([^"]*)"/g)]
        .map((a) => [a[1], decodeEntities(a[2])]);
      const el = new El(name, attrs);
      el.parentNode = stack[stack.length - 1];
      stack[stack.length - 1].children.push(el);
      if (!selfClose) stack.push(el);
    }
    return root;
  }
}

// --- Nạp các hàm thật từ mã nguồn giao diện ---
const examState = { images: [] };
let stubEntries = new Map();
const code = [
  sliceBetween("    function examXmlText", "    // Node có nằm trong"),
  sliceBetween("    // Node có nằm trong", "    // Số tự động của Word"),
  sliceBetween("    function examBytesToBase64", "    async function examImportFile"),
].join("\n");
const factory = new Function(
  "DOMParser", "examState", "examUnzip", "examDocxNumbering",
  `${code}\nreturn { examDocxExtractImages, examDocxToText };`,
);
const { examDocxExtractImages, examDocxToText } = factory(
  DOMParser,
  examState,
  async () => stubEntries,
  () => ({ prefix: () => "" }),
);

const enc = new TextEncoder();
const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3]);
const jpg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);
const rels = (pairs) => enc.encode(
  `<?xml version="1.0"?><Relationships>${pairs.map(([id, target]) =>
    `<Relationship Id="${id}" Target="${target}"/>`).join("")}</Relationships>`,
);

const documentXml = `<?xml version="1.0"?>
<w:document xmlns:w="urn:w" xmlns:a="urn:a" xmlns:r="urn:r" xmlns:mc="urn:mc" xmlns:v="urn:v">
<w:body>
<w:p><w:r><w:t>Câu 1: Nhìn hình rồi trả lời.</w:t></w:r>
<w:r><w:drawing><a:blip r:embed="rId1"/></w:drawing></w:r>
<w:r><mc:AlternateContent><mc:Choice><w:drawing><w:txbxContent>
<w:p><w:r><w:t>Chữ trong hộp</w:t></w:r><w:r><w:drawing><a:blip r:embed="rId5"/></w:drawing></w:r></w:p>
</w:txbxContent></w:drawing></mc:Choice>
<mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>
<w:p><w:r><w:t>Chữ trong hộp</w:t></w:r></w:p>
</w:txbxContent></v:textbox><v:imagedata r:id="rId5"/></v:shape></w:pict></mc:Fallback>
</mc:AlternateContent></w:r>
<w:r><w:drawing><a:blip r:link="rId9"/></w:drawing></w:r></w:p>
<w:p><w:r><w:t>A. Đúng</w:t></w:r></w:p>
</w:body></w:document>`;

stubEntries = new Map([
  ["word/document.xml", enc.encode(documentXml)],
  ["word/_rels/document.xml.rels", rels([["rId1", "media/image1.png"], ["rId5", "media/image2.png"]])],
  // Cùng mã rId1 nhưng ở đầu trang trỏ ảnh khác: quan hệ phải tách theo phần.
  ["word/header1.xml", enc.encode(`<w:hdr xmlns:w="urn:w" xmlns:a="urn:a" xmlns:r="urn:r"><w:p><w:r><w:drawing><a:blip r:embed="rId1"/></w:drawing></w:r></w:p></w:hdr>`)],
  ["word/_rels/header1.xml.rels", rels([["rId1", "media/image3.png"]])],
  // Đầu trang trang đầu dùng lại cùng logo: chỉ một mốc/cảnh báo.
  ["word/header2.xml", enc.encode(`<w:hdr xmlns:w="urn:w" xmlns:a="urn:a" xmlns:r="urn:r"><w:p><w:r><w:drawing><a:blip r:embed="rId1"/></w:drawing></w:r></w:p></w:hdr>`)],
  ["word/_rels/header2.xml.rels", rels([["rId1", "media/image3.png"]])],
  // Chân trang dùng VML imagedata (hình/hộp văn bản kiểu cũ).
  ["word/footer1.xml", enc.encode(`<w:ftr xmlns:w="urn:w" xmlns:v="urn:v" xmlns:r="urn:r"><w:p><w:r><w:pict><v:shape><v:imagedata r:id="rId2"/></v:shape></w:pict></w:r></w:p></w:ftr>`)],
  ["word/_rels/footer1.xml.rels", rels([["rId2", "media/image4.jpg"]])],
  ["word/media/image1.png", png],
  ["word/media/image2.png", png],
  ["word/media/image3.png", png],
  ["word/media/image4.jpg", jpg],
]);

const extracted = examDocxExtractImages(stubEntries);
assert.equal(extracted.images.length, 4, "phải trích cả ảnh đầu/chân trang và hộp văn bản");
assert.equal(extracted.embedMap.rId1, "img1");
assert.equal(extracted.embedMap.rId5, "img2", "ảnh trong hộp văn bản phải được trích");
assert.equal(extracted.embedMaps["word/header1.xml"].rId1, "img3",
  "rId1 ở đầu trang không được lẫn với rId1 ở nội dung chính");
assert.equal(extracted.embedMaps["word/footer1.xml"].rId2, "img4");
assert.deepEqual(
  extracted.extraMarkers.map((m) => [m.imageId, m.label]),
  [["img3", "đầu trang"], ["img4", "chân trang"]],
  "logo dùng lại ở hai đầu trang chỉ một mốc",
);
assert(extracted.warnings.some((w) => w.includes("đầu trang") && w.includes("[[IMG:img3]]")));
assert(extracted.warnings.some((w) => w.includes("chân trang") && w.includes("[[IMG:img4]]")));
assert(extracted.warnings.some((w) => w.includes("liên kết ngoài")),
  "ảnh liên kết ngoài phải cảnh báo, không bỏ lặng");
assert.equal(extracted.skipped.length, 0);

const text = await examDocxToText({ arrayBuffer: async () => new ArrayBuffer(0) });
const lines = text.split("\n");
assert.equal(lines[0], "[[IMG:img3]]", "mốc ảnh đầu trang đặt ở đầu văn bản");
assert.equal(lines[lines.length - 1], "[[IMG:img4]]", "mốc ảnh chân trang đặt ở cuối văn bản");
assert.equal(text.split("Chữ trong hộp").length - 1, 1,
  "chữ hộp văn bản không được trùng đôi Choice/Fallback");
assert.equal(text.split("[[IMG:img2]]").length - 1, 1,
  "ảnh hộp văn bản không được trùng đôi Choice/Fallback");
assert(text.includes("[[IMG:img1]]") && text.includes("Câu 1:"));
assert.deepEqual(examState.docxWarnings, extracted.warnings);

// Ảnh đầu/chân trang quá nặng hoặc thiếu file: báo rõ vị trí, không bỏ lặng.
const big = new Uint8Array(600 * 1024);
big.set(png);
const badEntries = new Map([
  ["word/document.xml", enc.encode(`<w:document xmlns:w="urn:w"><w:body/></w:document>`)],
  ["word/footer1.xml", enc.encode(`<w:ftr xmlns:w="urn:w" xmlns:a="urn:a" xmlns:r="urn:r"><w:p><w:r><w:drawing><a:blip r:embed="rId1"/><a:blip r:embed="rId2"/></w:drawing></w:r></w:p></w:ftr>`)],
  ["word/_rels/footer1.xml.rels", rels([["rId1", "media/big.png"]])],
  ["word/media/big.png", big],
]);
const bad = examDocxExtractImages(badEntries);
assert.equal(bad.images.length, 0);
assert(bad.skipped.some((s) => s.includes("chân trang") && s.includes("big.png")),
  `ảnh chân trang quá nặng phải báo rõ: ${bad.skipped}`);
assert(bad.skipped.some((s) => s.includes("chân trang") && s.includes("rId2")),
  `ảnh thiếu quan hệ phải báo rõ: ${bad.skipped}`);

console.log("exam-docx-import.test.mjs: OK (ảnh đầu trang/chân trang/hộp văn bản, cảnh báo rõ)");
