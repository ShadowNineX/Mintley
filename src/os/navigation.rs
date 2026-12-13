use crate::os::touch::Zone;

/// Input actions that Mintley's shell can route to the foreground view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationInput {
    Touch(Zone),
    Sleep,
    Back,
    Connectivity,
    Move(i32),
    Group(i32),
    Page(i32),
    Vertical(i32),
    Select,
    Delete,
    Character(char),
}

impl NavigationInput {
    pub fn activates(self) -> bool {
        matches!(self, Self::Touch(Zone::Center) | Self::Select)
    }

    pub fn goes_back(self) -> bool {
        matches!(self, Self::Touch(Zone::Left) | Self::Back)
    }
}
