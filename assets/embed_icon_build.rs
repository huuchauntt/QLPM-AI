// Shared Windows icon + application-manifest embedding, included by
// the build.rs of every binary crate (teacher-core, agent, installer):
//
//     include!("../../assets/embed_icon_build.rs");
//
// On Windows targets it compiles assets/qlpm-ai.rc (icon resource
// ID 1 -> assets/qlpm-ai.ico, plus RT_MANIFEST resource ID 1 ->
// assets/app.manifest: Common-Controls 6 visual styles,
// PerMonitorV2 DPI awareness, supportedOS) and links the result
// into the .exe, so Explorer, shortcuts, the taskbar and the tray
// all show the QLPM-AI icon and the windows are themed/sharp.
// Non-Windows targets are a no-op, so Linux builds keep working.
//
// Resource compiler search, in order:
//   MSVC target: $RC, rc.exe on PATH, rc.exe from the newest installed
//     Windows Kit, llvm-rc, then llvm-windres (its COFF output also
//     links with MSVC). GitHub windows-latest has rc.exe in the Windows
//     Kit even though it is not on PATH.
//   GNU target: $WINDRES, <arch>-w64-mingw32-windres, windres,
//     llvm-windres, then llvm-rc + llvm-cvtres.
// If no resource compiler is found (or QLPM_ICON_FORCE_MANUAL=1), a
// COFF object with a .rsrc section is generated directly from the
// .ico and app.manifest in pure Rust, mirroring cvtres/windres
// output (.rsrc$01 directory + .rsrc$02 payloads, ADDR32NB
// relocations), so the icon AND the manifest still embed — the
// fallback must never silently drop Common-Controls 6 / DPI
// awareness.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let assets = manifest
        .join("../../assets")
        .canonicalize()
        .unwrap_or_else(|_| manifest.join("../../assets"));
    for name in ["qlpm-ai.ico.b64", "qlpm-ai.rc", "app.manifest", "embed_icon_build.rs"] {
        println!("cargo:rerun-if-changed={}", assets.join(name).display());
    }
    for var in ["RC", "WINDRES", "QLPM_ICON_FORCE_MANUAL"] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let target = env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    match embed_icon(&target, &assets, &out_dir) {
        Ok(object) => println!("cargo:rustc-link-arg={}", object.display()),
        Err(e) => panic!("QLPM-AI: khong nhung duoc icon vao .exe: {e}"),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CompilerKind {
    Rc,
    Windres,
}

fn embed_icon(target: &str, assets: &Path, out_dir: &Path) -> Result<PathBuf, String> {
    let ico = ensure_ico(assets)?;
    if env::var_os("QLPM_ICON_FORCE_MANUAL").is_none() {
        let mut errors = Vec::new();
        for (kind, compiler) in find_compilers(target) {
            match compile_rc(kind, &compiler, target, assets, out_dir) {
                Ok(object) => return Ok(object),
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            println!(
                "cargo:warning=QLPM-AI icon: resource compiler loi ({}), dung ban COFF tu sinh.",
                errors.join("; ")
            );
        }
    }
    // No usable resource compiler: generate the .rsrc COFF object here.
    // The manifest is read (and required) on this path too: embedding
    // only the icon would silently lose visual styles / DPI awareness.
    let manifest = fs::read(assets.join("app.manifest"))
        .map_err(|e| format!("thieu app.manifest: {e}"))?;
    let object = out_dir.join("qlpm-icon-manual.obj");
    let bytes = manual_coff(target, &fs::read(&ico).map_err(|e| e.to_string())?, &manifest)?;
    fs::write(&object, bytes).map_err(|e| e.to_string())?;
    Ok(object)
}

fn compile_rc(
    kind: CompilerKind,
    compiler: &Path,
    target: &str,
    assets: &Path,
    out_dir: &Path,
) -> Result<PathBuf, String> {
    let rc_file = assets.join("qlpm-ai.rc");
    match kind {
        CompilerKind::Windres => {
            let object = out_dir.join("qlpm-icon.obj");
            // BFD target name for GNU/llvm windres; retry without it if
            // this windres build does not know the name (its default is
            // the host arch, which matches on x64 build machines).
            let bfd = if target.starts_with("i686") {
                "pei-i386"
            } else if target.starts_with("aarch64") {
                "pe-aarch64-little"
            } else {
                "pe-x86-64"
            };
            for extra in [vec![format!("--target={bfd}")], Vec::new()] {
                let status = Command::new(compiler)
                    .arg("-I")
                    .arg(assets)
                    .args(&extra)
                    .args(["-O", "coff", "-o"])
                    .arg(&object)
                    .arg(&rc_file)
                    .status();
                if matches!(status, Ok(s) if s.success()) && object.exists() {
                    return Ok(object);
                }
            }
            Err(format!("{} khong bien dich duoc qlpm-ai.rc", compiler.display()))
        }
        CompilerKind::Rc => {
            let res = out_dir.join("qlpm-icon.res");
            let status = Command::new(compiler)
                .args(["/nologo", "/I"])
                .arg(assets)
                .arg("/fo")
                .arg(&res)
                .arg(&rc_file)
                .status();
            if !matches!(status, Ok(s) if s.success()) || !res.exists() {
                return Err(format!("{} khong bien dich duoc qlpm-ai.rc", compiler.display()));
            }
            if target.contains("msvc") {
                // link.exe links .res files directly.
                return Ok(res);
            }
            // GNU ld needs COFF: convert with llvm-cvtres if available.
            let cvtres = find_in_path(&["llvm-cvtres.exe", "llvm-cvtres"])
                .or_else(|| find_versioned_in_path("llvm-cvtres"));
            match cvtres {
                Some(cvtres) => {
                    let object = out_dir.join("qlpm-icon.obj");
                    let machine = if target.starts_with("i686") {
                        "IX86"
                    } else if target.starts_with("aarch64") {
                        "ARM64"
                    } else {
                        "X64"
                    };
                    let status = Command::new(&cvtres)
                        .arg(format!("/MACHINE:{machine}"))
                        .arg(format!("/OUT:{}", object.display()))
                        .arg(&res)
                        .status();
                    if matches!(status, Ok(s) if s.success()) && object.exists() {
                        Ok(object)
                    } else {
                        Err(format!("{} khong chuyen duoc .res sang COFF", cvtres.display()))
                    }
                }
                None => Err("co llvm-rc nhung khong co llvm-cvtres cho target GNU".into()),
            }
        }
    }
}

fn find_compilers(target: &str) -> Vec<(CompilerKind, PathBuf)> {
    let mut found: Vec<(CompilerKind, PathBuf)> = Vec::new();
    let mut push = |kind: CompilerKind, path: Option<PathBuf>| {
        if let Some(path) = path {
            if !found.iter().any(|(_, p)| *p == path) {
                found.push((kind, path));
            }
        }
    };
    if target.contains("msvc") {
        push(CompilerKind::Rc, env::var_os("RC").map(PathBuf::from));
        push(CompilerKind::Rc, find_in_path(&["rc.exe", "rc"]));
        push(CompilerKind::Rc, find_windows_kit_rc(target));
        push(CompilerKind::Rc, find_in_path(&["llvm-rc.exe", "llvm-rc"]));
        push(CompilerKind::Rc, find_versioned_in_path("llvm-rc"));
        push(CompilerKind::Rc, Some(PathBuf::from(r"C:\Program Files\LLVM\bin\llvm-rc.exe"))
            .filter(|p| p.exists()));
        push(CompilerKind::Windres, find_in_path(&["llvm-windres.exe", "llvm-windres"]));
        push(CompilerKind::Windres, find_versioned_in_path("llvm-windres"));
    } else {
        // GNU (mingw) target.
        push(CompilerKind::Windres, env::var_os("WINDRES").map(PathBuf::from));
        let prefix = if target.starts_with("i686") {
            "i686-w64-mingw32-windres"
        } else if target.starts_with("aarch64") {
            "aarch64-w64-mingw32-windres"
        } else {
            "x86_64-w64-mingw32-windres"
        };
        push(CompilerKind::Windres, find_in_path(&[prefix, "windres.exe", "windres"]));
        push(CompilerKind::Windres, find_in_path(&["llvm-windres.exe", "llvm-windres"]));
        push(CompilerKind::Windres, find_versioned_in_path("llvm-windres"));
        push(CompilerKind::Rc, find_in_path(&["llvm-rc.exe", "llvm-rc"]));
        push(CompilerKind::Rc, find_versioned_in_path("llvm-rc"));
    }
    found
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Distro LLVM tools are often version-suffixed (llvm-windres-23).
fn find_versioned_in_path(base: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    for dir in env::split_paths(&path_var) {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name
                    .strip_prefix(base)
                    .is_some_and(|rest| {
                        rest.strip_prefix('-').is_some_and(|v| {
                            !v.is_empty() && v.chars().all(|c| c.is_ascii_digit())
                        }) || rest == ".exe"
                    })
                    && entry.path().is_file()
                {
                    candidates.push(entry.path());
                }
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

/// rc.exe ships with the Windows SDK but is not on PATH; look in the
/// standard kit locations, newest version first.
fn find_windows_kit_rc(target: &str) -> Option<PathBuf> {
    let arch_dir = if target.starts_with("i686") {
        "x86"
    } else if target.starts_with("aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let roots = [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
        r"C:\Program Files (x86)\Windows Kits\8.1\bin",
        r"C:\Program Files\Windows Kits\8.1\bin",
    ];
    for root in roots {
        let root = Path::new(root);
        // Direct layout (8.1: bin\x64\rc.exe).
        let direct = root.join(arch_dir).join("rc.exe");
        if direct.is_file() {
            return Some(direct);
        }
        // Versioned layout (10: bin\10.0.26100.0\x64\rc.exe).
        if let Ok(entries) = fs::read_dir(root) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            versions.sort();
            for version in versions.iter().rev() {
                let candidate = version.join(arch_dir).join("rc.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------
// Manual COFF fallback: build the same .rsrc a resource compiler would.
// ---------------------------------------------------------------------

struct IcoFrame {
    width: u8,
    height: u8,
    color_count: u8,
    planes: u16,
    bit_count: u16,
    payload: Vec<u8>,
}

fn parse_ico(data: &[u8]) -> Result<Vec<IcoFrame>, String> {
    let u16le = |off: usize| -> Result<u16, String> {
        data.get(off..off + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| "file .ico bi cat ngan".to_string())
    };
    let u32le = |off: usize| -> Result<u32, String> {
        data.get(off..off + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| "file .ico bi cat ngan".to_string())
    };
    if u16le(0)? != 0 || u16le(2)? != 1 {
        return Err("file .ico khong hop le (khong phai ICONDIR)".into());
    }
    let count = u16le(4)? as usize;
    if count == 0 {
        return Err("file .ico khong co khung hinh nao".into());
    }
    let mut frames = Vec::new();
    for i in 0..count {
        let e = 6 + 16 * i;
        let size = u32le(e + 8)? as usize;
        let offset = u32le(e + 12)? as usize;
        let payload = data
            .get(offset..offset + size)
            .ok_or("file .ico bi cat ngan o du lieu anh")?
            .to_vec();
        frames.push(IcoFrame {
            width: *data.get(e).ok_or("file .ico bi cat ngan")?,
            height: *data.get(e + 1).ok_or("file .ico bi cat ngan")?,
            color_count: *data.get(e + 2).ok_or("file .ico bi cat ngan")?,
            planes: u16le(e + 4)?,
            bit_count: u16le(e + 6)?,
            payload,
        });
    }
    Ok(frames)
}

fn manual_coff(target: &str, ico_data: &[u8], manifest_data: &[u8]) -> Result<Vec<u8>, String> {
    let frames = parse_ico(ico_data)?;
    let (machine, reloc_type): (u16, u16) = if target.starts_with("i686") {
        (0x014c, 0x0007) // IMAGE_FILE_MACHINE_I386, IMAGE_REL_I386_DIR32NB
    } else if target.starts_with("aarch64") {
        (0xaa64, 0x0002) // IMAGE_FILE_MACHINE_ARM64, IMAGE_REL_ARM64_ADDR32NB
    } else {
        (0x8664, 0x0003) // IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB
    };
    const RT_ICON: u32 = 3;
    const RT_GROUP_ICON: u32 = 14;
    const RT_MANIFEST: u32 = 24;
    const LANG_EN_US: u32 = 1033;
    let n = frames.len();

    // Group payload: ICONDIR + one GRPICONDIRENTRY per frame, with the
    // frame's RT_ICON resource ID (1..=n) instead of a file offset.
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(n as u16).to_le_bytes());
    for (i, f) in frames.iter().enumerate() {
        group.push(f.width);
        group.push(f.height);
        group.push(f.color_count);
        group.push(0);
        group.extend_from_slice(&f.planes.to_le_bytes());
        group.extend_from_slice(&f.bit_count.to_le_bytes());
        group.extend_from_slice(&(f.payload.len() as u32).to_le_bytes());
        group.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }

    // Payload section (.rsrc$02): frame images then the group, each
    // 8-byte aligned like cvtres output.
    let mut payloads: Vec<u8> = Vec::new();
    let mut payload_offsets: Vec<u32> = Vec::new();
    for f in &frames {
        while payloads.len() % 8 != 0 {
            payloads.push(0);
        }
        payload_offsets.push(payloads.len() as u32);
        payloads.extend_from_slice(&f.payload);
    }
    while payloads.len() % 8 != 0 {
        payloads.push(0);
    }
    let group_offset = payloads.len() as u32;
    payloads.extend_from_slice(&group);
    while payloads.len() % 8 != 0 {
        payloads.push(0);
    }
    let manifest_offset = payloads.len() as u32;
    payloads.extend_from_slice(manifest_data);

    // Directory section (.rsrc$01) layout (types in ascending order,
    // as the resource loader binary-searches each directory):
    //   root dir (3 entries: RT_ICON, RT_GROUP_ICON, RT_MANIFEST)
    //   RT_ICON name dir (n entries), RT_GROUP_ICON name dir (1
    //   entry), RT_MANIFEST name dir (1 entry, ID 1 =
    //   CREATEPROCESS_MANIFEST_RESOURCE_ID)
    //   language dirs (n + 2, one entry each)
    //   data entries (n + 2)
    let root_size = 16 + 8 * 3;
    let icon_names_off = root_size;
    let group_names_off = icon_names_off + 16 + 8 * n;
    let manifest_names_off = group_names_off + 16 + 8;
    let lang_off = manifest_names_off + 16 + 8;
    let data_entries_off = lang_off + (n + 2) * (16 + 8);
    let dir_size = data_entries_off + (n + 2) * 16;

    let mut dir = vec![0u8; dir_size];
    let put_u32 = |buf: &mut [u8], off: usize, v: u32| {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    // IMAGE_RESOURCE_DIRECTORY: characteristics/time/version zeroed,
    // named entries 0, ID entries at +14.
    let write_dir_header = |buf: &mut [u8], off: usize, id_entries: u16| {
        buf[off + 14..off + 16].copy_from_slice(&id_entries.to_le_bytes());
    };
    write_dir_header(&mut dir, 0, 3);
    put_u32(&mut dir, 16, RT_ICON);
    put_u32(&mut dir, 20, 0x8000_0000 | icon_names_off as u32);
    put_u32(&mut dir, 24, RT_GROUP_ICON);
    put_u32(&mut dir, 28, 0x8000_0000 | group_names_off as u32);
    put_u32(&mut dir, 32, RT_MANIFEST);
    put_u32(&mut dir, 36, 0x8000_0000 | manifest_names_off as u32);

    write_dir_header(&mut dir, icon_names_off, n as u16);
    for i in 0..n {
        let e = icon_names_off + 16 + 8 * i;
        put_u32(&mut dir, e, (i + 1) as u32);
        put_u32(&mut dir, e + 4, 0x8000_0000 | (lang_off + i * 24) as u32);
    }
    write_dir_header(&mut dir, group_names_off, 1);
    put_u32(&mut dir, group_names_off + 16, 1); // group icon ID 1
    put_u32(
        &mut dir,
        group_names_off + 20,
        0x8000_0000 | (lang_off + n * 24) as u32,
    );
    write_dir_header(&mut dir, manifest_names_off, 1);
    // CREATEPROCESS_MANIFEST_RESOURCE_ID = 1.
    put_u32(&mut dir, manifest_names_off + 16, 1);
    put_u32(
        &mut dir,
        manifest_names_off + 20,
        0x8000_0000 | (lang_off + (n + 1) * 24) as u32,
    );

    // Language dirs point at data entries; data entries hold the RVA
    // (relocated), size, code page 0.
    let mut reloc_fields: Vec<(u32, u32)> = Vec::new(); // (field offset, payload offset)
    for i in 0..=(n + 1) {
        let lang = lang_off + i * 24;
        write_dir_header(&mut dir, lang, 1);
        put_u32(&mut dir, lang + 16, LANG_EN_US);
        put_u32(&mut dir, lang + 20, (data_entries_off + i * 16) as u32);
        let de = data_entries_off + i * 16;
        let (payload_off, payload_len) = if i < n {
            (payload_offsets[i], frames[i].payload.len())
        } else if i == n {
            (group_offset, group.len())
        } else {
            (manifest_offset, manifest_data.len())
        };
        put_u32(&mut dir, de, 0); // OffsetToData: filled by relocation
        put_u32(&mut dir, de + 4, payload_len as u32);
        reloc_fields.push((de as u32, payload_off));
    }

    // COFF object: header, two sections, raw data, relocations for
    // section 1, symbol table, string table.
    let header_size = 20;
    let section_table_size = 40 * 2;
    let dir_raw_off = header_size + section_table_size;
    let payload_raw_off = dir_raw_off + dir.len();
    let reloc_off = payload_raw_off + payloads.len();
    let symbol_off = reloc_off + reloc_fields.len() * 10;
    // Symbols: @feat.00, .rsrc$01 (+aux), .rsrc$02 (+aux), $R000000...
    let symbol_count = 1 + 2 + 2 + reloc_fields.len();

    let mut obj = Vec::new();
    let w16 = |obj: &mut Vec<u8>, v: u16| obj.extend_from_slice(&v.to_le_bytes());
    let w32 = |obj: &mut Vec<u8>, v: u32| obj.extend_from_slice(&v.to_le_bytes());
    w16(&mut obj, machine);
    w16(&mut obj, 2); // section count
    w32(&mut obj, 0); // timestamp
    w32(&mut obj, symbol_off as u32);
    w32(&mut obj, symbol_count as u32);
    w16(&mut obj, 0); // optional header size
    w16(&mut obj, 0); // characteristics

    let write_section = |obj: &mut Vec<u8>, name: &[u8; 8], size: usize, raw_off: usize,
                         reloc_ptr: u32, reloc_count: u16| {
        obj.extend_from_slice(name);
        obj.extend_from_slice(&0u32.to_le_bytes()); // virtual size
        obj.extend_from_slice(&0u32.to_le_bytes()); // virtual address
        obj.extend_from_slice(&(size as u32).to_le_bytes());
        obj.extend_from_slice(&(raw_off as u32).to_le_bytes());
        obj.extend_from_slice(&reloc_ptr.to_le_bytes());
        obj.extend_from_slice(&0u32.to_le_bytes()); // line numbers
        obj.extend_from_slice(&reloc_count.to_le_bytes());
        obj.extend_from_slice(&0u16.to_le_bytes());
        obj.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // initialized data, read
    };
    write_section(
        &mut obj,
        b".rsrc$01",
        dir.len(),
        dir_raw_off,
        reloc_off as u32,
        reloc_fields.len() as u16,
    );
    write_section(&mut obj, b".rsrc$02", payloads.len(), payload_raw_off, 0, 0);
    obj.extend_from_slice(&dir);
    obj.extend_from_slice(&payloads);

    // Relocations: symbol index of $R000000 is 5 (after @feat.00 and the
    // two section symbols with their aux entries).
    for (i, (field_off, _)) in reloc_fields.iter().enumerate() {
        w32(&mut obj, *field_off);
        w32(&mut obj, (5 + i) as u32);
        w16(&mut obj, reloc_type);
    }

    let write_symbol = |obj: &mut Vec<u8>, name: &str, value: u32, section: i16, aux: u8| {
        let mut name_bytes = [0u8; 8];
        name_bytes[..name.len().min(8)].copy_from_slice(&name.as_bytes()[..name.len().min(8)]);
        obj.extend_from_slice(&name_bytes);
        obj.extend_from_slice(&value.to_le_bytes());
        obj.extend_from_slice(&section.to_le_bytes());
        obj.extend_from_slice(&0u16.to_le_bytes()); // type
        obj.push(3); // IMAGE_SYM_CLASS_STATIC
        obj.push(aux);
    };
    write_symbol(&mut obj, "@feat.00", 0x11, -1, 0);
    write_symbol(&mut obj, ".rsrc$01", 0, 1, 1);
    // Aux section definition: length, reloc count, line count, checksum,
    // number, selection, padding.
    w32(&mut obj, dir.len() as u32);
    w16(&mut obj, reloc_fields.len() as u16);
    w16(&mut obj, 0);
    w32(&mut obj, 0);
    w16(&mut obj, 0);
    obj.push(0);
    obj.extend_from_slice(&[0u8; 3]);
    write_symbol(&mut obj, ".rsrc$02", 0, 2, 1);
    w32(&mut obj, payloads.len() as u32);
    w16(&mut obj, 0);
    w16(&mut obj, 0);
    w32(&mut obj, 0);
    w16(&mut obj, 0);
    obj.push(0);
    obj.extend_from_slice(&[0u8; 3]);
    for (i, (_, payload_off)) in reloc_fields.iter().enumerate() {
        write_symbol(&mut obj, &format!("$R{i:06}"), *payload_off, 2, 0);
    }
    w32(&mut obj, 4); // string table: size only, no strings
    Ok(obj)
}


/// The .ico is stored in the repo as base64 text (qlpm-ai.ico.b64) so it
/// can travel through text-only snapshot pushes; materialize the binary
/// next to it on first Windows build. The WiX packaging step runs after
/// `cargo build` and picks the generated assets/qlpm-ai.ico up for the
/// MSI / Apps & Features icon.
fn ensure_ico(assets: &Path) -> Result<PathBuf, String> {
    let ico = assets.join("qlpm-ai.ico");
    if ico.exists() {
        return Ok(ico);
    }
    let b64 = fs::read_to_string(assets.join("qlpm-ai.ico.b64"))
        .map_err(|e| format!("thieu qlpm-ai.ico.b64: {e}"))?;
    let bytes = base64_decode(&b64)?;
    fs::write(&ico, &bytes).map_err(|e| format!("khong ghi duoc {}: {e}", ico.display()))?;
    Ok(ico)
}

fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Result<u32, String> {
        match c {
            b'A'..=b'Z' => Ok((c - b'A') as u32),
            b'a'..=b'z' => Ok((c - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((c - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("ky tu base64 khong hop le: {}", c as char)),
        }
    }
    let clean: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return Err("base64 icon sai do dai".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let mut n: u32 = 0;
        for &c in chunk {
            n = (n << 6) | if c == b'=' { 0 } else { val(c)? };
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}
