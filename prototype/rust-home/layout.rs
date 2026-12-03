//! Built-in presentation themes; configuration and app state are shared.
use crate::{Key, Screen};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Layout {
    Collage,
    #[default]
    Retro,
}

impl Layout {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value { "collage" => Some(Self::Collage), "retro" => Some(Self::Retro), _ => None }
    }

    pub(crate) fn id(self) -> &'static str {
        match self { Self::Collage => "collage", Self::Retro => "retro" }
    }

    pub(crate) fn label(self) -> &'static str {
        match self { Self::Collage => "Collage", Self::Retro => "Retro" }
    }

    pub(crate) fn next(self) -> Self {
        match self { Self::Collage => Self::Retro, Self::Retro => Self::Collage }
    }

    // A theme can opt in screen-by-screen, without a separate app stack.
    pub(crate) fn for_screen(self, screen: Screen) -> Self {
        match screen {
            Screen::Home => self,
            _ => Self::Collage,
        }
    }

    pub(crate) fn home_focus(self, selected: usize, key: Key) -> usize {
        // Both layouts have the same logical order, even though Collage is
        // horizontal and Retro is vertical. Keep both keyboard axes usable.
        const ORDER: [usize; 4] = [0, 1, 2, 3];
        let at = ORDER.iter().position(|&item| item == selected).unwrap_or(0);
        let step = match key { Key::Right | Key::Down => 1, Key::Left | Key::Up => -1, _ => 0 };
        ORDER[(at as isize + step).rem_euclid(ORDER.len() as isize) as usize]
    }
}
