//! Needs no agent: opening a session sends nothing. Passes where net-snmp is
//! absent, there being nothing to check then.

use blitz_netsnmp::{Connection, Security, Settings, VERSION_3, available};
use std::ffi::CString;

#[test]
fn a_peer_starting_with_a_dash_is_not_an_option() {
    if !available() {
        return;
    }
    let log = std::env::temp_dir().join(format!("netsnmp-host-{}.log", std::process::id()));
    let settings = Settings {
        version: VERSION_3,
        peername: CString::new(format!("-Lf{}", log.display())).unwrap(),
        community: c"user".into(),
        security: Some(Security {
            level: c"noAuthNoPriv".into(),
            authentication: None,
            privacy: None,
            context_name: None,
            context_engine_id: None,
        }),
        timeout: 1000,
        retries: 0,
    };
    drop(Connection::open(&settings));
    let made = log.exists();
    let _ = std::fs::remove_file(&log);
    assert!(!made, "the peer's name was read as an option");
}
