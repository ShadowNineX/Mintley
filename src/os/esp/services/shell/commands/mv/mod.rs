pub(super) const USAGE: &str = "mv SOURCE ... DEST";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_mv);
