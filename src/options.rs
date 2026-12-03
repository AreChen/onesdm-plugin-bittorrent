use std::num::NonZeroU32;

use librqbit::{
    AddTorrent, DhtSessionConfig, ListenerMode, ListenerOptions, SessionOptions, generate_peer_id,
    limits::LimitsConfig,
};
use ndm_plugin_sdk::{DownloadRequest, FailureReason};
use serde_json::Value;

pub(crate) fn session(
    request: &DownloadRequest,
    source: &AddTorrent<'_>,
    inspect: bool,
) -> Result<SessionOptions, FailureReason> {
    let enabled = |key, fallback| {
        request
            .options
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(fallback)
    };
    let limit = |key, maximum| {
        request
            .options
            .get(key)
            .map(|value| {
                value
                    .as_u64()
                    .filter(|value| *value <= maximum)
                    .map(|value| value as u32)
                    .ok_or(FailureReason::InvalidOptions)
            })
            .transpose()
    };
    let download = limit("download-limit", 1048576)?.unwrap_or_default();
    let upload = limit("upload-limit", 1048576)?.unwrap_or_default();
    let peers = limit("peer-limit", 128)?;
    if peers == Some(0) {
        return Err(FailureReason::InvalidOptions);
    }
    let profile = match request.options.get("client-profile") {
        None => "auto",
        Some(Value::String(profile)) => profile.as_str(),
        Some(_) => return Err(FailureReason::InvalidOptions),
    };
    let profile = match profile {
        "auto" if crate::metadata::uses_cgpeers_tracker(source) => "qbittorrent",
        "auto" => "bittorrent",
        profile => profile,
    };
    let (peer_id, client_name_and_version) = match profile {
        "bittorrent" => (
            Some(generate_peer_id(b"-BT7a50-")),
            Some("BitTorrent/7.10.5".to_owned()),
        ),
        "qbittorrent" => (
            Some(generate_peer_id(b"-qB5100-")),
            Some("qBittorrent/5.1.0".to_owned()),
        ),
        "rqbit" => (None, None),
        "custom" => {
            let user_agent = request
                .options
                .get("user-agent")
                .and_then(Value::as_str)
                .filter(|agent| {
                    !agent.trim().is_empty()
                        && agent.len() <= 256
                        && agent.bytes().all(|byte| (32..127).contains(&byte))
                })
                .ok_or(FailureReason::InvalidOptions)?;
            (None, Some(user_agent.to_owned()))
        }
        _ => return Err(FailureReason::InvalidOptions),
    };
    let listen = (!inspect || enabled("utp", false)).then(|| ListenerOptions {
        mode: if enabled("utp", false) {
            ListenerMode::TcpAndUtp
        } else {
            ListenerMode::TcpOnly
        },
        enable_upnp_port_forwarding: !inspect && enabled("upnp", false),
        ..Default::default()
    });
    Ok(SessionOptions {
        peer_id,
        client_name_and_version,
        dht: enabled("dht", true).then(|| DhtSessionConfig {
            persistence: None,
            ..Default::default()
        }),
        listen,
        disable_local_service_discovery: !enabled("local-discovery", false),
        peer_limit: Some(
            peers.unwrap_or_else(|| request.download_threads.map_or(16, |n| n.get().min(128)))
                as usize,
        ),
        ratelimits: LimitsConfig {
            download_bps: NonZeroU32::new(download * 1024),
            upload_bps: NonZeroU32::new(upload * 1024),
        },
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(options: Value) -> DownloadRequest {
        serde_json::from_value(json!({
            "task_id": "139bcc4d-20cc-405b-9626-cf3ae12e161e",
            "source": {"kind": "file", "path": "fixture.torrent"},
            "workspace": "workspace",
            "options": options,
        }))
        .unwrap()
    }

    #[test]
    fn client_profiles_set_matching_tracker_and_peer_identification() {
        let source =
            AddTorrent::from_url("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
        for (profile, prefix, name) in [
            (None, b"-BT7a50-", "BitTorrent/7.10.5"),
            (Some("auto"), b"-BT7a50-", "BitTorrent/7.10.5"),
            (Some("bittorrent"), b"-BT7a50-", "BitTorrent/7.10.5"),
            (Some("qbittorrent"), b"-qB5100-", "qBittorrent/5.1.0"),
        ] {
            let input = request(
                profile.map_or_else(|| json!({}), |profile| json!({"client-profile": profile})),
            );
            let options = session(&input, &source, false).unwrap();
            let id = options.peer_id.unwrap();
            assert_eq!(&id.0[..8], prefix);
            assert_eq!(options.client_name_and_version.as_deref(), Some(name));
            assert_ne!(id, session(&input, &source, true).unwrap().peer_id.unwrap());
        }
        let native = session(&request(json!({"client-profile": "rqbit"})), &source, false).unwrap();
        assert!(native.peer_id.is_none());
        assert!(native.client_name_and_version.is_none());
    }

    #[test]
    fn legacy_and_automatic_profiles_choose_qbittorrent_for_cgpeers() {
        let source = AddTorrent::from_bytes(
            b"d8:announce35:https://tracker.cgpeers.to/announce4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:012345678901234567897:privatei1eee".as_slice(),
        );
        for (values, prefix, name) in [
            (json!({}), b"-qB5100-", "qBittorrent/5.1.0"),
            (
                json!({"client-profile": "auto"}),
                b"-qB5100-",
                "qBittorrent/5.1.0",
            ),
            (
                json!({"client-profile": "bittorrent"}),
                b"-BT7a50-",
                "BitTorrent/7.10.5",
            ),
        ] {
            let options = session(&request(values), &source, false).unwrap();
            assert_eq!(&options.peer_id.unwrap().0[..8], prefix);
            assert_eq!(options.client_name_and_version.as_deref(), Some(name));
        }
    }

    #[test]
    fn custom_user_agent_retains_native_peer_identification() {
        let options = session(
            &request(json!({"client-profile": "custom", "user-agent": "OnesDM/1.0"})),
            &AddTorrent::from_bytes(Vec::new()),
            false,
        )
        .unwrap();
        assert!(options.peer_id.is_none());
        assert_eq!(
            options.client_name_and_version.as_deref(),
            Some("OnesDM/1.0")
        );
    }

    #[test]
    fn invalid_client_profiles_and_header_values_are_rejected() {
        for options in [
            json!({"client-profile": "unknown"}),
            json!({"client-profile": 1}),
            json!({"client-profile": "custom"}),
            json!({"client-profile": "custom", "user-agent": " "}),
            json!({"client-profile": "custom", "user-agent": "OnesDM\r\nInjected: yes"}),
            json!({"client-profile": "custom", "user-agent": "x".repeat(257)}),
        ] {
            assert!(matches!(
                session(
                    &request(options),
                    &AddTorrent::from_bytes(Vec::new()),
                    false
                ),
                Err(FailureReason::InvalidOptions)
            ));
        }
    }
}
