pub(super) const USAGE: &str = "tail [-n COUNT] FILE";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_tail);
