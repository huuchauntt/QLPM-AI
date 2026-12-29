//! Embed the QLPM-AI app icon (assets/qlpm-ai.ico, resource ID 1) into
//! CaiDat_QLPM_AI.exe on Windows; no-op on other targets. Shared logic lives in
//! assets/embed_icon_build.rs so all three .exe files stay in sync.
include!("../../assets/embed_icon_build.rs");
