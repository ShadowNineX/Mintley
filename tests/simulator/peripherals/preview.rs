use super::*;

fn touch_at(point: (f32, f32), size: (usize, usize)) -> Option<Zone> {
    touch_x_at(point, size).and_then(|x| Zone::at(x, WIDTH))
}

#[test]
fn preview_taps_are_limited_to_the_three_touchbar_zones() {
    let size = (936, 750);
    for (x, y, expected) in [
        (0., 701., None),
        (0., 702., Some(Zone::Left)),
        (311., 749., Some(Zone::Left)),
        (312., 702., Some(Zone::Center)),
        (624., 702., Some(Zone::Right)),
        (935., 749., Some(Zone::Right)),
        (936., 749., None),
        (935., 750., None),
        (-1., 710., None),
    ] {
        assert_eq!(touch_at((x, y), size), expected);
    }
}

#[test]
fn resized_preview_ignores_letterbox_margins() {
    assert_eq!(touch_at((0., 725.), (1136, 750)), None);
    assert_eq!(touch_at((256., 725.), (1136, 750)), Some(Zone::Left));
    assert_eq!(touch_at((880., 825.), (936, 950)), Some(Zone::Right));
    assert_eq!(touch_at((880., 850.), (936, 950)), None);
    assert_eq!(touch_at((0., 0.), (0, 0)), None);
}
