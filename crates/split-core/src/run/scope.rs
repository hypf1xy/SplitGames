//! `systemd --user` transient `.scope` orchestration via `zbus 6` (`splitgames.md` §3).
//!
//! Creates a dedicated `splitgames-<slug>-p<slot>-<pid>.scope` unit for each launched
//! player slot so resource limits (`CPUWeight`, `MemoryHigh`) and clean cgroup teardown
//! work without `sudo` or child PID tracking races. Falls back cleanly if user D-Bus or
//! delegated cgroup controllers are unavailable.

use zbus::{Array, Connection, OwnedObjectPath, Variant};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeLimits {
    pub cpu_weight: Option<u64>,
    pub memory_high_mb: Option<u64>,
}

pub fn scope_unit_name(slug: &str, slot: usize, pid: u32) -> String {
    let mut safe_slug: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    while safe_slug.contains("..") {
        safe_slug = safe_slug.replace("..", "_");
    }
    let suffix = format!("-p{slot}-{pid}.scope");
    let max_slug_len = 200usize.saturating_sub("splitgames-".len() + suffix.len());
    if safe_slug.len() > max_slug_len {
        safe_slug.truncate(max_slug_len);
    }
    let base = if safe_slug.is_empty() {
        "game"
    } else {
        safe_slug.as_str()
    };
    format!("splitgames-{base}{suffix}")
}

pub fn valid_scope_unit_name(unit: &str) -> bool {
    !unit.is_empty()
        && unit.len() <= 200
        && !unit.contains("..")
        && unit.starts_with("splitgames-")
        && unit.ends_with(".scope")
        && unit
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn clamp_cpu_weight(w: u64) -> u64 {
    w.clamp(1, 10_000)
}

fn memory_high_bytes(mb: u64) -> u64 {
    mb.clamp(64, 1_048_576).saturating_mul(1024 * 1024)
}

fn build_scope_properties<'a>(
    pid: u32,
    description: &'a str,
    limits: &ScopeLimits,
) -> Vec<(&'a str, Variant<'a>)> {
    let mut props: Vec<(&'a str, Variant<'a>)> = vec![
        ("PIDs", Variant::Array(Array::from(vec![pid]))),
        ("Description", Variant::from(description)),
        ("CollectMode", Variant::from("inactive-or-failed")),
    ];
    if let Some(w) = limits.cpu_weight {
        props.push(("CPUWeight", Variant::from(clamp_cpu_weight(w))));
    }
    if let Some(mb) = limits.memory_high_mb {
        props.push(("MemoryHigh", Variant::from(memory_high_bytes(mb))));
    }
    props
}

/// True only for delegation / unsupported-property D-Bus failures, where a
/// retry without cgroup controller properties is meaningful. Transient
/// errors (timeout, disconnect, IO) must not trigger a fallback.
fn is_delegation_error(e: &zbus::Error) -> bool {
    match e {
        zbus::Error::FDO(inner) => matches!(
            **inner,
            zbus::fdo::Error::AccessDenied(_)
                | zbus::fdo::Error::UnknownProperty(_)
                | zbus::fdo::Error::InvalidArgs(_)
        ),
        zbus::Error::MethodError(name, _, _) => {
            let n = name.as_str();
            n.ends_with(".Error.InvalidProperty")
                || n.ends_with(".Error.UnknownProperty")
                || n.ends_with(".Error.AccessDenied")
                || n == "org.freedesktop.DBus.Error.UnknownProperty"
                || n == "org.freedesktop.DBus.Error.AccessDenied"
        }
        _ => false,
    }
}

/// True only for the exact `NoSuchUnit` D-Bus error name (not a substring
/// of the rendered error text).
fn is_no_such_unit(e: &zbus::Error) -> bool {
    matches!(
        e,
        zbus::Error::MethodError(name, _, _) if name.as_str() == "org.freedesktop.systemd1.Error.NoSuchUnit"
    )
}

async fn call_start_transient(
    conn: &Connection,
    unit: &str,
    pid: u32,
    description: &str,
    limits: &ScopeLimits,
) -> Result<OwnedObjectPath, zbus::Error> {
    let props = build_scope_properties(pid, description, limits);
    let aux: Vec<(&str, Vec<(&str, Variant<'_>)>)> = Vec::new();
    let reply = conn
        .call_method(
            Some("org.freedesktop.systemd1"),
            "/org/freedesktop/systemd1",
            Some("org.freedesktop.systemd1.Manager"),
            "StartTransientUnit",
            &(unit, "fail", props, aux),
        )
        .await?;
    reply.body().deserialize()
}

pub fn start_transient_slot_scope(
    slug: &str,
    slot: usize,
    pid: u32,
    limits: &ScopeLimits,
) -> Result<String, String> {
    if pid <= 1 {
        return Err(format!("invalid PID {pid} for transient scope"));
    }
    let unit = scope_unit_name(slug, slot, pid);
    if !valid_scope_unit_name(&unit) {
        return Err(format!("invalid generated unit name: {unit}"));
    }
    let desc = format!("SplitGames {slug} slot P{slot}");

    zbus::block_on(async {
        let conn = Connection::session()
            .await
            .map_err(|e| format!("session dbus connect: {e}"))?;
        match call_start_transient(&conn, &unit, pid, &desc, limits).await {
            Ok(_) => Ok(unit.clone()),
            Err(first_err) if (limits.cpu_weight.is_some() || limits.memory_high_mb.is_some())
                && is_delegation_error(&first_err) => {
                // Retry without cgroup controller properties in case user slice lacks delegation.
                let basic = ScopeLimits::default();
                call_start_transient(&conn, &unit, pid, &desc, &basic)
                    .await
                    .map(|_| unit.clone())
                    .map_err(|e| format!("StartTransientUnit({unit}): {e} (after {first_err})"))
            }
            Err(e) => Err(format!("StartTransientUnit({unit}): {e}")),
        }
    })
}

pub fn stop_transient_scope(unit: &str) -> Result<(), String> {
    if !valid_scope_unit_name(unit) {
        return Err(format!("refused invalid scope unit name: {unit}"));
    }
    zbus::block_on(async {
        let conn = Connection::session()
            .await
            .map_err(|e| format!("session dbus connect: {e}"))?;
        let res = conn
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "StopUnit",
                &(unit, "replace"),
            )
            .await;
        match res {
            Ok(_) => Ok(()),
            Err(e) => {
                if is_no_such_unit(&e) {
                    Ok(())
                } else {
                    Err(format!("StopUnit({unit}): {e}"))
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_naming_sanitizes_and_validates() {
        let u = scope_unit_name("elden-ring", 2, 4242);
        assert_eq!(u, "splitgames-elden-ring-p2-4242.scope");
        assert!(valid_scope_unit_name(&u));

        let bad = scope_unit_name("../bad slug", 1, 99);
        assert_eq!(bad, "splitgames-__bad_slug-p1-99.scope");
        assert!(valid_scope_unit_name(&bad));
        assert!(!valid_scope_unit_name("splitgames-a..b-p1-99.scope"));
        assert!(!valid_scope_unit_name("user@1000.service"));
        assert!(!valid_scope_unit_name("splitgames-a/b.scope"));
    }

    #[test]
    fn resource_limits_clamp_and_build_expected_properties() {
        let lim = ScopeLimits {
            cpu_weight: Some(25_000),
            memory_high_mb: Some(16),
        };
        let props = build_scope_properties(1234, "desc", &lim);
        let keys: Vec<&str> = props.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            keys,
            vec!["PIDs", "Description", "CollectMode", "CPUWeight", "MemoryHigh"]
        );
        assert_eq!(clamp_cpu_weight(25_000), 10_000);
        assert_eq!(clamp_cpu_weight(0), 1);
        assert_eq!(memory_high_bytes(16), 64 * 1024 * 1024);
        assert_eq!(memory_high_bytes(4096), 4096 * 1024 * 1024);
    }

    #[test]
    fn delegation_error_matching_is_structural() {
        let denied = zbus::Error::FDO(Box::new(zbus::fdo::Error::AccessDenied("x".into())));
        assert!(is_delegation_error(&denied));
        let timeout = zbus::Error::FDO(Box::new(zbus::fdo::Error::Timeout("x".into())));
        assert!(!is_delegation_error(&timeout));
        assert!(!is_delegation_error(&zbus::Error::Failure("NoSuchUnit somewhere".into())));
        assert!(!is_no_such_unit(&zbus::Error::Failure("NoSuchUnit".into())));
    }

    #[test]
    fn stop_rejects_non_splitgames_unit_names() {
        assert!(stop_transient_scope("plasmashell.service").is_err());
        assert!(stop_transient_scope("splitgames-a/b.scope").is_err());
    }
}
