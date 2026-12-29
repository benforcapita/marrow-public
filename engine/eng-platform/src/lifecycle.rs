//! The window lifecycle as a pure state machine. The windowed loop feeds it
//! host window facts; it answers whether to present and what the surface
//! must do. Zero-size and minimized windows suspend presentation exactly
//! while they last; close finishes the in-flight tick and drops everything.

/// A fact the host window reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowFact {
    /// The window's drawable size changed. Zero means suspended.
    Resized { width: u32, height: u32 },
    /// The window gained or lost keyboard focus.
    Focused(bool),
    /// The window was minimized or restored.
    Minimized(bool),
    /// The user or the pilot asked to close.
    CloseRequested,
}

/// Whether a frame may be presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// Draw and present.
    Present,
    /// Frame scopes are no-ops; nothing crashes.
    Suspended,
    /// Finish the in-flight tick, drop surface and window, report, exit.
    Closing,
}

/// What `eng-gpu` must do to the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceAction {
    /// Reconfigure to this size; zero size is how frames learn to no-op.
    Reconfigure { width: u32, height: u32 },
    /// The run drops its handles and never presents again. The session's
    /// inner state is the process-lifetime leak the `Copy` access pattern
    /// shares with the testing environment; the OS reclaims it at exit.
    Drop,
}

/// The answer to one fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub presentation: Presentation,
    pub surface: Option<SurfaceAction>,
}

/// The state machine itself. No host handles, no time: facts in, decisions
/// out.
pub struct Lifecycle {
    width: u32,
    height: u32,
    minimized: bool,
    closing: bool,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

impl Lifecycle {
    pub fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            minimized: false,
            closing: false,
        }
    }

    /// Feeds one fact; answers the presentation state and any surface action.
    pub fn apply(&mut self, fact: WindowFact) -> Decision {
        if self.closing {
            return Decision {
                presentation: Presentation::Closing,
                surface: None,
            };
        }
        let surface = match fact {
            WindowFact::CloseRequested => {
                self.closing = true;
                return Decision {
                    presentation: Presentation::Closing,
                    surface: Some(SurfaceAction::Drop),
                };
            }
            WindowFact::Resized { width, height } => {
                self.width = width;
                self.height = height;
                Some(SurfaceAction::Reconfigure { width, height })
            }
            WindowFact::Minimized(minimized) => {
                self.minimized = minimized;
                self.reconfigure_if_sized()
            }
            WindowFact::Focused(_) => self.reconfigure_if_sized(),
        };
        Decision {
            presentation: self.presentation(),
            surface,
        }
    }

    fn reconfigure_if_sized(&self) -> Option<SurfaceAction> {
        if self.width > 0 && self.height > 0 {
            Some(SurfaceAction::Reconfigure {
                width: self.width,
                height: self.height,
            })
        } else {
            None
        }
    }

    /// The current presentation state, without feeding a fact. Querying
    /// never mutates the machine.
    pub fn presentation(&self) -> Presentation {
        if self.closing {
            return Presentation::Closing;
        }
        if self.width == 0 || self.height == 0 || self.minimized {
            Presentation::Suspended
        } else {
            Presentation::Present
        }
    }
}
