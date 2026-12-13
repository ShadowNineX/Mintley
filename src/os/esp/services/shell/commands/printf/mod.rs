pub(super) const USAGE: &str = "printf FORMAT [ARG ...]";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_printf);
