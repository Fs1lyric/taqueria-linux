//! The desktop's own look, from the XDG desktop portal (`org.freedesktop.appearance`): dark or
//! light, the accent colour, and a change hook. Without a portal: dark, no accent.

use zbus::{
    blocking::{Connection, MessageIterator},
    zvariant::{OwnedValue, Value},
};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.Settings";
const NS: &str = "org.freedesktop.appearance";

/// The desktop's accent colour as 0xRRGGBB (the portal's `accent-color`), if it sets one.
/// The name is the Windows one the app already uses.
pub fn windows_accent() -> Option<u32> {
    read("accent-color").as_ref().and_then(accent_from)
}

/// The desktop prefers dark (`color-scheme` 1). No portal or no preference: dark, taqueria's
/// own default look.
pub fn system_dark() -> bool {
    read("color-scheme").as_ref().map_or(true, dark_from)
}

/// Call `f` (on a background thread: just flag and wake, don't touch UI) whenever the colour
/// scheme or accent changes. Call once.
pub fn watch(f: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("accent".into())
        .spawn(move || {
            let Ok(conn) = Connection::session() else { return };
            let Ok(rule) = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface(IFACE)
                .and_then(|b| b.member("SettingChanged"))
                .map(|b| b.build())
            else {
                return;
            };
            let Ok(signals) = MessageIterator::for_match_rule(rule, &conn, None) else { return };
            for msg in signals.flatten() {
                let ns = msg.body().deserialize::<(String, String, OwnedValue)>().map(|(ns, ..)| ns).unwrap_or_default();
                if ns == NS {
                    f();
                }
            }
        })
        .expect("spawn accent thread");
}

fn read(key: &str) -> Option<OwnedValue> {
    let conn = Connection::session().ok()?;
    let msg = conn.call_method(Some(DEST), PATH, Some(IFACE), "ReadOne", &(NS, key)).or_else(|_| conn.call_method(Some(DEST), PATH, Some(IFACE), "Read", &(NS, key))).ok()?;
    msg.body().deserialize::<OwnedValue>().ok()
}

/// The older `Read` call wraps the value in one more variant; look through it.
fn inner<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(b) => inner(b),
        v => v,
    }
}

fn dark_from(v: &OwnedValue) -> bool {
    match inner(v) {
        // 0 no preference, 1 dark, 2 light.
        Value::U32(n) => *n != 2,
        _ => true,
    }
}

fn accent_from(v: &OwnedValue) -> Option<u32> {
    let Value::Structure(s) = inner(v) else { return None };
    let f = s.fields();
    let c = |i: usize| match f.get(i) {
        Some(Value::F64(x)) if (0.0..=1.0).contains(x) => Some((x * 255.).round() as u32),
        _ => None,
    };
    Some(c(0)? << 16 | c(1)? << 8 | c(2)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::StructureBuilder;

    fn owned(v: Value<'_>) -> OwnedValue {
        v.try_to_owned().unwrap()
    }

    #[test]
    fn dark_unless_light_is_asked_for() {
        assert!(dark_from(&owned(Value::U32(1))));
        assert!(dark_from(&owned(Value::U32(0))));
        assert!(!dark_from(&owned(Value::U32(2))));
        assert!(!dark_from(&owned(Value::Value(Box::new(Value::U32(2))))));
    }

    #[test]
    fn accent_from_rgb_doubles() {
        let s = StructureBuilder::new().add_field(1.0f64).add_field(0.5f64).add_field(0.0f64).build().unwrap();
        assert_eq!(accent_from(&owned(Value::Structure(s))), Some(0xff8000));
        let out_of_range = StructureBuilder::new().add_field(-1.0f64).add_field(0.5f64).add_field(0.0f64).build().unwrap();
        assert_eq!(accent_from(&owned(Value::Structure(out_of_range))), None);
    }
}
