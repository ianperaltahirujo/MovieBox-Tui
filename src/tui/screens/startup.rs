use crate::tui::{state::AppState, theme::Theme};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Padding, Paragraph},
};

pub fn draw(frame: &mut Frame, area: Rect, state: &mut AppState, theme: &Theme) {
    let is_wide = !state.basic_terminal && area.width >= 85;
    let is_narrow = !is_wide;
    let (logo_text, logo_width, logo_height) = super::home::logo_art(is_narrow, is_wide, false);

    let panel_width = (logo_width + 8)
        .min(area.width.saturating_sub(4))
        .max(40);
    let panel_height = (logo_height + 7).min(area.height.saturating_sub(2));
    let panel = centered_rect(panel_width, panel_height, area);
    let block = Block::default()
        .title(Line::from(vec![
            Span::styled(" MOVIEBOX ", theme.title),
            Span::styled("· STARTUP ", theme.text_dim),
        ]))
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border_focus)
        .padding(Padding::new(3, 3, 1, 1));
    let inner = block.inner(panel);
    frame.render_widget(block, panel);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(logo_height),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let logo_pad = inner.width.saturating_sub(logo_width) / 2;
    let logo_rect = Rect {
        x: inner.x + logo_pad,
        width: logo_width.min(inner.width),
        ..rows[0]
    };
    frame.render_widget(
        Paragraph::new(logo_text)
            .alignment(Alignment::Left)
            .style(theme.title),
        logo_rect,
    );

    let version_rect = Rect {
        x: inner.x + logo_pad,
        width: logo_width.min(inner.width),
        ..rows[1]
    };
    frame.render_widget(
        Paragraph::new(format!("v{}", env!("CARGO_PKG_VERSION")))
            .alignment(Alignment::Right)
            .style(theme.text_dim.add_modifier(Modifier::BOLD)),
        version_rect,
    );

    let dots = match (state.tick_count / 4) % 4 {
        0 => "",
        1 => ".",
        2 => "..",
        _ => "...",
    };

    frame.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(
            format!("Checking GitHub for a newer release{dots}"),
            theme.text,
        )]))
        .alignment(Alignment::Center),
        rows[3],
    );

    let footer = Rect {
        x: panel.x,
        y: panel.y.saturating_add(panel.height),
        width: panel.width,
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("CURRENT  ", theme.muted),
            Span::styled(
                format!("v{}", env!("CARGO_PKG_VERSION")),
                theme.text_dim.add_modifier(Modifier::BOLD),
            ),
            Span::styled("   •   AUTOMATIC UPDATES ON", theme.muted),
        ]))
        .alignment(Alignment::Center),
        footer,
    );
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height: height.min(area.height),
    }
}
