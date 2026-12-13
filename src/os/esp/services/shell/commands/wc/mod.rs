pub(super) const USAGE: &str = "wc [FILE ...]";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_wc);
