/// Every shape the island can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Hidden,
    TinyClock,
    SmallClock,
    Clock,
    Circle,
    Music,
    /// The same in the taskbar, with buttons instead of the title.
    MusicControls,
    SmallMusic,
    DiscMusic,
    TinyMusic,
    LineMusic,
    /// Volume or brightness, as a pill, a small pill or a ring.
    Level,
    SmallLevel,
    LevelRing,
    /// The timer alone, where the usual look has no room for it.
    Timer,
    /// Something arrived: a message, or a battery running low.
    Notice,
    ClockCard,
    MusicCard,
    /// Files parked on the island, or what was copied.
    Shelf,
}

impl Surface {
    pub const ALL: [Surface; 19] = [
        Self::Hidden,
        Self::TinyClock,
        Self::SmallClock,
        Self::Clock,
        Self::Circle,
        Self::Music,
        Self::MusicControls,
        Self::SmallMusic,
        Self::DiscMusic,
        Self::TinyMusic,
        Self::LineMusic,
        Self::Level,
        Self::SmallLevel,
        Self::LevelRing,
        Self::Timer,
        Self::Notice,
        Self::ClockCard,
        Self::MusicCard,
        Self::Shelf,
    ];

    /// Width and height in units of 1/96 inch, before the island's own size setting.
    pub fn size(self) -> (f64, f64) {
        match self {
            Surface::Hidden => (100.0, 28.0),
            Surface::TinyClock => (64.0, 24.0),
            Surface::SmallClock => (112.0, 30.0),
            Surface::Clock => (210.0, 38.0),
            Surface::Circle | Surface::DiscMusic | Surface::LevelRing => (38.0, 38.0),
            Surface::Music | Surface::MusicControls => (236.0, 38.0),
            Surface::SmallMusic | Surface::Timer => (112.0, 30.0),
            Surface::TinyMusic => (84.0, 24.0),
            Surface::LineMusic => (120.0, 10.0),
            Surface::Level => (264.0, 38.0),
            Surface::SmallLevel => (150.0, 30.0),
            Surface::Notice => (320.0, 54.0),
            Surface::ClockCard => (400.0, 150.0),
            Surface::MusicCard => (400.0, 172.0),
            Surface::Shelf => (380.0, 136.0),
        }
    }

    pub fn is_card(self) -> bool {
        matches!(self, Surface::ClockCard | Surface::MusicCard | Surface::Shelf)
    }

    pub fn has_bars(self) -> bool {
        matches!(self, Surface::Music | Surface::MusicControls | Surface::SmallMusic | Surface::DiscMusic | Surface::TinyMusic | Surface::MusicCard)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Music {
    None,
    /// Paused for a while: only the open card shows it.
    Resting,
    /// Playing, or paused a moment ago.
    Active,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerShows {
    No,
    Counting,
    Ringing,
}

/// What decides the shape.
#[derive(Clone, Copy)]
pub struct Inputs {
    /// A full-screen app is in front and the island hides for it.
    pub hidden_for_app: bool,
    /// The shelf was opened, and the pointer hasn't left it.
    pub shelf: bool,
    pub hovering: bool,
    /// The volume or brightness just changed.
    pub level_showing: bool,
    pub notice_showing: bool,
    /// Another song just came on.
    pub song_showing: bool,
    pub timer: TimerShows,
    pub music: Music,
    /// The looks chosen for when nothing is happening, and for music.
    pub idle_look: Surface,
    pub music_look: Surface,
}

/// Which shape to show. The order is the priority.
pub fn choose(i: Inputs) -> Surface {
    if i.hidden_for_app {
        // You set the timer yourself, so unlike a message its end does show.
        return if i.timer == TimerShows::Ringing { Surface::Timer } else { Surface::Hidden };
    }
    if i.shelf {
        return Surface::Shelf;
    }
    if i.hovering {
        return if i.music == Music::None { Surface::ClockCard } else { Surface::MusicCard };
    }
    let resting = match i.music_look {
        _ if i.music != Music::Active => i.idle_look,
        // These have no room for a timer beside the song.
        Surface::DiscMusic if i.timer != TimerShows::No => Surface::Circle,
        Surface::TinyMusic | Surface::LineMusic if i.timer != TimerShows::No => Surface::SmallMusic,
        look => look,
    };
    if !i.level_showing {
        return match resting {
            _ if i.notice_showing => Surface::Notice,
            // The pill with the name. A timer would take the name's place.
            _ if i.song_showing && i.music == Music::Active && i.timer == TimerShows::No => Surface::Music,
            Surface::Hidden | Surface::TinyClock if i.timer != TimerShows::No => Surface::Timer,
            look => look,
        };
    }
    // A level takes the form of what it covers.
    match resting {
        Surface::Circle | Surface::DiscMusic => Surface::LevelRing,
        Surface::TinyClock | Surface::SmallClock | Surface::SmallMusic | Surface::TinyMusic | Surface::LineMusic => Surface::SmallLevel,
        _ => Surface::Level,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REST: Inputs = Inputs {
        hidden_for_app: false,
        shelf: false,
        hovering: false,
        level_showing: false,
        notice_showing: false,
        song_showing: false,
        timer: TimerShows::No,
        music: Music::None,
        idle_look: Surface::Clock,
        music_look: Surface::Music,
    };

    #[test]
    fn hovering_opens_a_card_and_leaving_returns_to_the_right_look() {
        for idle_look in [Surface::Hidden, Surface::TinyClock, Surface::Clock, Surface::Circle] {
            for (music, card, look) in [
                (Music::None, Surface::ClockCard, idle_look),
                (Music::Resting, Surface::MusicCard, idle_look),
                (Music::Active, Surface::MusicCard, Surface::SmallMusic),
            ] {
                let rest = Inputs { music, idle_look, music_look: Surface::SmallMusic, ..REST };
                assert_eq!(choose(rest), look);
                assert_eq!(choose(Inputs { hovering: true, ..rest }), card);
                assert_eq!(choose(Inputs { hovering: true, level_showing: true, ..rest }), card);
            }
        }
    }

    #[test]
    fn a_level_takes_the_form_of_what_it_covers() {
        let level = Inputs { level_showing: true, ..REST };
        for (idle_look, form) in [
            (Surface::Hidden, Surface::Level),
            (Surface::Clock, Surface::Level),
            (Surface::TinyClock, Surface::SmallLevel),
            (Surface::Circle, Surface::LevelRing),
        ] {
            assert_eq!(choose(Inputs { idle_look, ..level }), form);
        }
        let playing = Inputs { music: Music::Active, idle_look: Surface::Circle, ..level };
        assert_eq!(choose(playing), Surface::Level);
        assert_eq!(choose(Inputs { music_look: Surface::SmallMusic, ..playing }), Surface::SmallLevel);
        for (music_look, form) in [
            (Surface::DiscMusic, Surface::LevelRing),
            (Surface::TinyMusic, Surface::SmallLevel),
            (Surface::LineMusic, Surface::SmallLevel),
        ] {
            assert_eq!(choose(Inputs { music_look, ..playing }), form);
        }
    }

    #[test]
    fn the_smallest_music_looks_make_way_for_a_timer() {
        for (music_look, with_timer) in [
            (Surface::Music, Surface::Music),
            (Surface::SmallMusic, Surface::SmallMusic),
            (Surface::DiscMusic, Surface::Circle),
            (Surface::TinyMusic, Surface::SmallMusic),
            (Surface::LineMusic, Surface::SmallMusic),
        ] {
            let playing = Inputs { music: Music::Active, music_look, ..REST };
            assert_eq!(choose(playing), music_look);
            for timer in [TimerShows::Counting, TimerShows::Ringing] {
                assert_eq!(choose(Inputs { timer, ..playing }), with_timer);
            }
        }
        let paused = Inputs { music: Music::Resting, music_look: Surface::LineMusic, ..REST };
        assert_eq!(choose(paused), Surface::Clock);
    }

    #[test]
    fn a_notice_waits_for_the_pointer_and_the_volume_but_not_for_the_idle_look() {
        let notice = Inputs { notice_showing: true, ..REST };
        for (idle_look, music) in [(Surface::Hidden, Music::None), (Surface::Clock, Music::Active)] {
            assert_eq!(choose(Inputs { idle_look, music, ..notice }), Surface::Notice);
        }
        assert_eq!(choose(Inputs { hovering: true, ..notice }), Surface::ClockCard);
        assert_eq!(choose(Inputs { level_showing: true, ..notice }), Surface::Level);
    }

    #[test]
    fn another_song_shows_its_name_for_a_moment_where_nothing_else_is_in_the_way() {
        for music_look in [Surface::Music, Surface::SmallMusic, Surface::DiscMusic, Surface::TinyMusic, Surface::LineMusic] {
            let song = Inputs { song_showing: true, music: Music::Active, music_look, ..REST };
            assert_eq!(choose(song), Surface::Music);
            assert_eq!(choose(Inputs { notice_showing: true, ..song }), Surface::Notice);
            assert_eq!(choose(Inputs { hovering: true, ..song }), Surface::MusicCard);
            assert_eq!(choose(Inputs { shelf: true, ..song }), Surface::Shelf);
            assert_eq!(choose(Inputs { hidden_for_app: true, ..song }), Surface::Hidden);
            // The level and the timer do as without it.
            for other in [Inputs { level_showing: true, ..song }, Inputs { timer: TimerShows::Counting, ..song }] {
                assert_eq!(choose(other), choose(Inputs { song_showing: false, ..other }));
            }
        }
        assert_eq!(choose(Inputs { song_showing: true, ..REST }), Surface::Clock);
    }

    #[test]
    fn a_timer_gets_its_own_pill_where_the_look_has_no_room() {
        let counting = Inputs { timer: TimerShows::Counting, ..REST };
        for (idle_look, shape) in [
            (Surface::Hidden, Surface::Timer),
            (Surface::TinyClock, Surface::Timer),
            (Surface::Clock, Surface::Clock),
            (Surface::Circle, Surface::Circle),
        ] {
            assert_eq!(choose(Inputs { idle_look, ..counting }), shape);
        }
        assert_eq!(choose(Inputs { music: Music::Active, ..counting }), Surface::Music);
        let game = Inputs { hidden_for_app: true, hovering: true, ..counting };
        assert_eq!(choose(game), Surface::Hidden);
        assert_eq!(choose(Inputs { timer: TimerShows::Ringing, ..game }), Surface::Timer);
    }

    #[test]
    fn nothing_shows_over_a_full_screen_app() {
        let all = Inputs { hidden_for_app: true, hovering: true, level_showing: true, music: Music::Active, ..REST };
        assert_eq!(choose(all), Surface::Hidden);
        assert_eq!(choose(Inputs { shelf: true, ..all }), Surface::Hidden);
        assert_eq!(choose(Inputs { shelf: true, hidden_for_app: false, ..all }), Surface::Shelf);
    }
}
