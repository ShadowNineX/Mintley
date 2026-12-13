pub(super) const USAGE: &str = "head [-n COUNT] FILE";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_head);
