use mintley::apps::trmnl::wire::Source;
use std::env;

/// Credentials enter the emulator over its existing private stdin pipe.
pub fn boot_commands() -> Vec<String> {
    let graphic_env = |name| {
        env::var(name).ok().filter(|value| {
            !value.is_empty()
                && value.len() <= 512
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        })
    };
    let mut commands = Vec::new();
    if let Some(token) = graphic_env("MINTLEY_TRMNL_DEVICE_TOKEN") {
        commands.push(format!("^device-token {token}\n"));
    }
    if let (Some(token), Some(id)) = (
        graphic_env("MINTLEY_TRMNL_ACCOUNT_TOKEN"),
        graphic_env("MINTLEY_TRMNL_DEVICE_ID").and_then(|id| id.parse::<u64>().ok()),
    ) {
        commands.push(format!("^account {id} {token}\n"));
    }
    if let Some(server) = graphic_env("MINTLEY_TRMNL_SERVER") {
        commands.push(format!("^server {server}\n"));
    }
    if let Some(source) =
        graphic_env("MINTLEY_TRMNL_SOURCE").and_then(|value| Source::parse(&value))
    {
        commands.push(format!("^source {}\n", source.code()));
    }
    commands
}
