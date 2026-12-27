use super::*;
#[derive(Default)]
pub(crate) struct Icons(morgan_ui::motion::Icons);
fn duration(key: &str) -> f32 {
    morgan_ui::motion::duration(match key {
        "rooms:sync" => "sync",
        "nav-stats" => "stats",
        "ui:draw" => "shuffle",
        "rooms" | "lobby" => "users",
        k => k,
    })
}
impl Icons {
    pub(crate) fn start(&mut self, key: &str) -> bool {
        if !matches!(
            key,
            "settings"
                | "stats"
                | "theme"
                | "lobby"
                | "rooms"
                | "lobby:refresh"
                | "rooms:sync"
                | "rooms:trusted"
                | "rooms:manual"
                | "ui:draw"
                | "ui:copy"
                | "ui:pool"
                | "ui:roster"
        ) && !["seat-", "nav-", "destination-", "ui:position:", "ui:lock:"]
            .iter()
            .any(|prefix| key.starts_with(prefix))
        {
            return false;
        }
        self.0.play(key, duration(key))
    }
    pub(crate) fn tick(&mut self, enabled: bool) -> bool {
        self.0.tick(enabled)
    }
}
impl Board {
    pub(crate) fn action_icon(&self, key: &str, icon: &str, n: f32, color: u32) -> Div {
        self.ui.icons.0.icon(key, icon, n, color)
    }
    pub(super) fn moving_glyph(
        &self,
        key: &str,
        icon: &str,
        glyph: &'static [u8],
        n: f32,
        color: u32,
    ) -> Div {
        self.ui.icons.0.glyph(key, icon, glyph, n, color)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn hover_click_and_reduced_motion() {
        let mut icons = Icons::default();
        assert!(icons.start("settings"));
        assert!(!icons.start("settings"));
        assert!(icons.start("stats"));
        assert_eq!(icons.0.active_count(), 2);
        assert!(icons.start("seat-0"));
        assert!(!icons.start("seat-0"));
        assert!(icons.start("seat-1"));
        assert!(icons.start("lobby:refresh"));
        for key in [
            "discord:picker",
            "rooms:quick",
            "lobby:follow",
            "ui:roles",
            "ui:heroes",
            "close",
            "stats:clear",
        ] {
            assert!(!icons.start(key));
        }
        assert!(!icons.tick(false));
        assert_eq!(icons.0.progress("settings"), 1.);
    }
}
