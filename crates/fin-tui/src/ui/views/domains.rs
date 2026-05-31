use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, Wrap},
};

use crate::{
    app::App,
    fetch::{DomainAuditTableRow, DomainReportTableRow, DomainsDashboardPayload},
    ui::widgets::{format_minor_compact, render_empty_state, truncate_text},
};

const WIDE_BREAKPOINT: u16 = 128;

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    selected_row: usize,
    payload: &DomainsDashboardPayload,
    app: &App,
) {
    if payload.rows.is_empty() && payload.audit_rows.is_empty() {
        render_empty_state(frame, area, "No domain data.", app.theme);
        return;
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(10)])
        .split(area);

    frame.render_widget(summary_panel(payload, app), sections[0]);

    let body = if sections[1].width >= WIDE_BREAKPOINT {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(sections[1])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(9), Constraint::Length(9)])
            .split(sections[1])
    };

    render_domain_table(frame, body[0], selected_row, &payload.rows, app);
    render_audit_table(frame, body[1], &payload.audit_rows, app);
}

fn summary_panel(payload: &DomainsDashboardPayload, app: &App) -> Paragraph<'static> {
    let totals = payload.rows.iter().fold((0_i64, 0_i64, 0_i64), |acc, row| {
        (
            acc.0 + row.inflow_minor,
            acc.1 + row.outflow_minor,
            acc.2 + row.net_minor,
        )
    });
    let unknown = payload
        .audit_rows
        .iter()
        .find(|row| row.domain == "UNKNOWN")
        .map(|row| row.transaction_count)
        .unwrap_or_default();

    Paragraph::new(vec![
        Line::from(vec![
            Span::styled("domains ", app.theme.section_heading),
            Span::styled(
                format!(
                    "{} to {} | groups {}",
                    payload.from_date,
                    payload.to_date,
                    payload.groups.join(", ")
                ),
                app.theme.body,
            ),
        ]),
        Line::from(vec![
            Span::styled("totals ", app.theme.section_heading),
            Span::styled(
                format!(
                    "in {} | out {} | net {}",
                    format_minor_compact(totals.0),
                    format_minor_compact(totals.1),
                    signed_minor(totals.2),
                ),
                app.theme.body,
            ),
            Span::styled(" | unknown rows ", app.theme.section_heading),
            Span::styled(unknown.to_string(), app.theme.footer_meta),
        ]),
    ])
    .wrap(Wrap { trim: false })
}

fn render_domain_table(
    frame: &mut Frame<'_>,
    area: Rect,
    selected_row: usize,
    rows: &[DomainReportTableRow],
    app: &App,
) {
    if rows.is_empty() {
        render_empty_state(frame, area, "No domain report rows.", app.theme);
        return;
    }

    let visible_rows = area.height.saturating_sub(3) as usize;
    let offset = if visible_rows == 0 {
        0
    } else if selected_row >= visible_rows {
        selected_row + 1 - visible_rows
    } else {
        0
    };
    let end = if visible_rows == 0 {
        rows.len()
    } else {
        (offset + visible_rows).min(rows.len())
    };

    let header = Row::new(vec![
        Cell::from("domain").style(app.theme.section_heading),
        Cell::from("label").style(app.theme.section_heading),
        Cell::from("out").style(app.theme.section_heading),
        Cell::from("in").style(app.theme.section_heading),
        Cell::from("net").style(app.theme.section_heading),
        Cell::from("share").style(app.theme.section_heading),
        Cell::from("rows").style(app.theme.section_heading),
    ]);
    let table_rows = rows[offset..end].iter().enumerate().map(|(index, row)| {
        let visual_index = offset + index;
        let style = if visual_index == selected_row {
            app.theme.selected
        } else {
            app.theme.body
        };
        Row::new(vec![
            Cell::from(row.domain.clone()),
            Cell::from(truncate_text(&row.label, 18)),
            Cell::from(format_minor_compact(row.outflow_minor)),
            Cell::from(format_minor_compact(row.inflow_minor)),
            Cell::from(Span::styled(
                signed_minor(row.net_minor),
                signed_minor_style(row.net_minor, app),
            )),
            Cell::from(format!("{:.1}%", row.outflow_share_pct)),
            Cell::from(row.transaction_count.to_string()),
        ])
        .style(style)
    });

    frame.render_widget(
        Table::new(
            table_rows,
            [
                Constraint::Length(11),
                Constraint::Length(18),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(7),
                Constraint::Length(6),
            ],
        )
        .header(header)
        .column_spacing(1)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(Span::styled(" Domain Report ", app.theme.section_heading)),
        ),
        area,
    );
}

fn render_audit_table(frame: &mut Frame<'_>, area: Rect, rows: &[DomainAuditTableRow], app: &App) {
    if rows.is_empty() {
        render_empty_state(frame, area, "No audit rows.", app.theme);
        return;
    }

    let header = Row::new(vec![
        Cell::from("domain").style(app.theme.section_heading),
        Cell::from("rows").style(app.theme.section_heading),
        Cell::from("total").style(app.theme.section_heading),
        Cell::from("latest").style(app.theme.section_heading),
    ]);
    let table_rows = rows.iter().take(18).map(|row| {
        Row::new(vec![
            Cell::from(row.domain.clone()),
            Cell::from(row.transaction_count.to_string()),
            Cell::from(format_minor_compact(row.total_minor)),
            Cell::from(
                row.latest_posted_date
                    .as_deref()
                    .unwrap_or("n/a")
                    .to_owned(),
            ),
        ])
    });

    frame.render_widget(
        Table::new(
            table_rows,
            [
                Constraint::Length(11),
                Constraint::Length(7),
                Constraint::Length(10),
                Constraint::Length(10),
            ],
        )
        .header(header)
        .column_spacing(1)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(Span::styled(" Audit ", app.theme.section_heading)),
        ),
        area,
    );
}

fn signed_minor(value: i64) -> String {
    if value > 0 {
        return format!("+{}", format_minor_compact(value));
    }
    format_minor_compact(value)
}

fn signed_minor_style(value: i64, app: &App) -> ratatui::style::Style {
    if value >= 0 {
        app.theme.section_heading
    } else {
        app.theme.body
    }
}
