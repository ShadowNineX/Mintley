pub(super) const USAGE: &str = "cp SOURCE ... DEST";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_cp);
