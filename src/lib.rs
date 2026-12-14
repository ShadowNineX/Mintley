//! Shared Mintley OS, applications and device protocols.
pub use mintley_apps as apps;
mod device;
pub mod drivers;
pub use mintley_api as api;
mod wire;
pub mod os {
    pub use mintley_core::*;
    pub use mintley_services::{
        access, network as network_policy, package, password, shared, slots, workers,
    };
    #[cfg(feature = "ui")]
    pub use mintley_shell::session;

    pub mod runtime {
        pub use crate::device::Device;
        pub use mintley_apps::focus::TimerStorage;
        pub use mintley_core::runtime::Event;
    }

    pub mod timer {
        pub use mintley_apps::focus::{
            Command, SESSION_MINUTES, SESSION_MS, SNAPSHOT_LEN, Timer, View,
        };
    }

    pub mod wire {
        pub use crate::wire::*;
    }
}
#[cfg(feature = "ui")]
pub use mintley_shell as ui;
