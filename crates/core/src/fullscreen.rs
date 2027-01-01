//! Whether the window in front is a full-screen app. From Islet's `FullscreenWatcher.cs`.

/// Edges in pixels.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Edges {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy)]
pub struct Front {
    pub window: Edges,
    /// It has a title bar, or edges to drag, as apps have that draw their own title bar.
    pub framed: bool,
    pub maximised: bool,
    /// The same app was full screen a moment ago.
    pub was_fullscreen: bool,
}

/// A game takes the size of the resolution it wants before the screen changes to it, and may not
/// cover the screen until then. `is_mode` says whether the screen can have that width and height.
pub fn looks_fullscreen(front: Front, screen: Edges, is_mode: impl Fn(i32, i32) -> bool) -> bool {
    /// Windows can be out by a pixel or two when it scales the sizes it reports.
    const SLACK: i32 = 2;
    let w = front.window;
    let covers = w.left <= screen.left + SLACK
        && w.top <= screen.top + SLACK
        && w.right >= screen.right - SLACK
        && w.bottom >= screen.bottom - SLACK;
    if covers {
        // An ordinary maximised window covers it too, when the taskbar hides itself.
        return !(front.maximised && front.framed);
    }
    !front.framed
        && (front.was_fullscreen
            || (w.left, w.top) == (screen.left, screen.top) && is_mode(w.right - w.left, w.bottom - w.top))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(place: (i32, i32), size: (i32, i32), framed: bool, maximised: bool, was_fullscreen: bool) -> bool {
        let window = Edges { left: place.0, top: place.1, right: place.0 + size.0, bottom: place.1 + size.1 };
        let screen = Edges { left: 0, top: 0, right: 1920, bottom: 1080 };
        let front = Front { window, framed, maximised, was_fullscreen };
        looks_fullscreen(front, screen, |w, h| [(1280, 960), (1280, 720)].contains(&(w, h)))
    }

    #[test]
    fn covering_the_screen_is_full_screen_unless_its_a_maximised_window() {
        assert!(looks((0, 0), (1920, 1080), false, false, false));
        assert!(looks((0, 0), (1919, 1079), false, false, false));
        assert!(!looks((0, 0), (1920, 1080), true, true, false));
    }

    #[test]
    fn a_game_sized_for_a_lower_resolution_counts_before_the_screen_changes() {
        assert!(looks((0, 0), (1280, 960), false, false, false));
        assert!(!looks((0, 0), (1280, 960), true, false, false));
        assert!(!looks((320, 60), (1280, 960), false, false, false));
        assert!(!looks((0, 0), (1000, 700), false, false, false));
    }

    #[test]
    fn a_full_screen_app_still_counts_mid_switch_but_not_once_in_a_window() {
        assert!(looks((320, 60), (1000, 700), false, false, true));
        assert!(!looks((320, 60), (1000, 700), true, false, true));
    }
}
