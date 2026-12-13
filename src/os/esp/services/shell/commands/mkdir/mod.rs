pub(super) const USAGE: &str = "mkdir [-p] DIR ...";
pub(super) const HANDLER: super::Handler = super::Handler::Upstream(esp_idf_sys::cmd_mkdir);
