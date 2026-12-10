//! What the CLIs on the CLI side of the agent panel may do and what they get (`[cli_chat]`),
//! under the CLIs found on this machine.
use egui::{RichText, Ui};
use tiny_core::config::{CliAccess, CliChatConfig};
use tiny_ui::design;

use super::layout;

/// The caption above the access choices.
pub(super) const ACCESS: &str = "What CLIs may do";
/// The switch that hands the enabled MCP servers to every CLI session.
pub(super) const MCP_SERVERS: &str = "Give CLIs my MCP servers (Settings → MCP Servers)";

/// Draws the access choices and the MCP switch for `cli`; returns the settings to save when
/// one of them changed.
pub(super) fn controls(ui: &mut Ui, cli: &CliChatConfig) -> Option<CliChatConfig> {
    let mut next = None;
    ui.add_space(2.0 * design::UNIT);
    ui.label(RichText::new(ACCESS).strong());
    ui.horizontal_wrapped(|ui| {
        for access in CliAccess::ALL {
            let chosen = access == cli.access;
            let segment = design::segment(ui, access.label(), access.about(), chosen);
            crate::shell::smoke::publish_button(ui.ctx(), access.label(), segment.rect);
            if segment.clicked() && !chosen {
                next = Some(CliChatConfig {
                    access,
                    ..cli.clone()
                });
            }
        }
    });
    layout::note(ui, cli.access.about());
    let mut on = cli.mcp_servers;
    let toggle = ui.checkbox(&mut on, MCP_SERVERS).on_hover_text(
        "Each CLI session also gets the enabled servers of [mcp.servers], beside the \
         editor's own ([cli_chat] mcp_servers).",
    );
    crate::shell::smoke::publish_button(ui.ctx(), MCP_SERVERS, toggle.rect);
    if toggle.changed() {
        next = Some(CliChatConfig {
            mcp_servers: on,
            ..cli.clone()
        });
    }
    next
}
