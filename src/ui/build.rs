fn main() -> Result<(), slint_build::CompileError> {
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer)
        // A single set of scalable glyphs fits alongside the ESP services.
        .with_sdf_fonts(true);
    slint_build::compile_with_config("focus-panel.slint", config)
}
