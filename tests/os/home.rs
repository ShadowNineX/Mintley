use super::*;
use crate::apps::{AppId, Startup};

#[test]
fn startup_ids_survive_reboots_and_do_not_conflict_with_home() {
    for name in [
        "-",
        "home",
        "trmnl",
        "clock",
        "focus",
        "settings",
        "long-app-name-012345",
    ] {
        let start = Startup::parse(name).unwrap();
        let mut bytes = vec![];
        start.encode(&mut bytes);
        assert!(bytes.len() <= Startup::MAX_BYTES);
        assert_eq!(Startup::decode(&bytes), Some(start));
        assert_eq!(start.token(), name);
    }
    assert!(matches!(
        Startup::parse("home"),
        Some(Startup(Some(AppId::User(_))))
    ));
    assert_eq!(Startup::decode(b"\x02clock"), None);
    assert_eq!(Startup::parse("-"), Some(Startup(None)));
}

#[test]
fn home_is_launcher_first_and_focus_is_optional() {
    let mut layout = Layout::default();
    assert_eq!(layout.position(Kind::Focus), None);
    assert_eq!(
        layout.get(0),
        Some(Widget {
            kind: Kind::Clock,
            wide: true
        })
    );
    assert!(layout.add(Kind::Focus));
    assert!(!layout.add(Kind::Focus));
    assert!(layout.move_to(5, 0));
    assert!(layout.resize(0));
    assert_eq!(layout.position(Kind::Focus), Some(0));
    let mut bytes = vec![];
    layout.encode(&mut bytes);
    assert_eq!(Layout::decode(&bytes), Some(layout));
    assert!(layout.remove(0));
    assert!(!layout.remove(usize::MAX));
    assert!(!layout.resize(MAX_WIDGETS));
    assert_eq!(layout, Layout::default());
}

#[test]
fn wide_widgets_do_not_overlap_at_any_size_or_page_break() {
    for sizes in 0..(1 << MAX_WIDGETS) {
        let mut layout = Layout::empty();
        let mut occupied = std::collections::BTreeSet::new();
        for index in 0..MAX_WIDGETS {
            let id = UserAppId::parse(&format!("widget-{:013}", index)).unwrap();
            assert!(layout.add(Kind::Shortcut(id)));
            if sizes & (1 << index) != 0 {
                layout.resize(index);
            }
            let (page, row, column) = layout.placement(index).unwrap();
            assert!(row < ROWS && column < 2);
            assert!(occupied.insert((page, row, column)));
            if layout.get(index).unwrap().wide {
                assert_eq!(column, 0);
                assert!(occupied.insert((page, row, 1)));
            }
        }
        let text = layout.encode_text();
        assert_eq!(text.len(), Layout::MAX_BYTES);
        assert_eq!(Layout::parse(&text), Some(layout));
        assert!(!layout.add(Kind::Apps));
    }
}

#[test]
fn settings_reject_duplicates_truncation_and_invalid_shortcuts() {
    for malformed in [
        "",
        "2",
        "1,+p,-p",
        "1,ä",
        "1,-",
        "1,",
        "1,-@",
        "1,+@settings",
        "1,+@../apps",
        "1,-c,+t,-a,-p,-f,-s,-@x",
    ] {
        assert_eq!(Layout::parse(malformed), None, "{malformed}");
    }
    assert_eq!(Layout::parse("1"), Some(Layout::empty()));
}

#[test]
fn legacy_clock_keeps_its_widget_and_startup_choice() {
    assert_eq!(Startup::parse("clock"), Some(Startup(Some(AppId::Clock))));
    for (old, new) in [
        ("1,-@clock,+t", "1,-c,+t"),
        ("1,-@clock,-a,+c", "1,-a,+c"),
        ("1,+c,-@clock,-a", "1,+c,-a"),
    ] {
        assert_eq!(Layout::parse(old).unwrap().encode_text(), new);
    }
    for bad in ["1,-c,-c", "1,+c,x@clock", "1,+@clock,-@clock"] {
        assert!(Layout::parse(bad).is_none());
    }
}
