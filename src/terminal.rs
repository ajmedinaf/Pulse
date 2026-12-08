use crate::AppResult;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use pulse::{
    config::{MAX_CONCURRENCY, MAX_REQUESTS, Scenario},
    engine::{Engine, FixtureInfo, Live, Run},
    report,
    workload::Workload,
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, Borders, Gauge, List, ListItem, Paragraph, Row, Sparkline, Table, Tabs, Wrap,
    },
};
use std::{
    collections::VecDeque,
    io::{self, IsTerminal as _},
    time::Duration,
};
use tokio::{sync::watch, task::JoinHandle};
use tokio_util::sync::CancellationToken;

const PAPER: Color = Color::Rgb(12, 19, 29);
const INK: Color = Color::Rgb(225, 234, 244);
const MUTED: Color = Color::Rgb(154, 177, 200);
const BORDER: Color = Color::Rgb(56, 81, 106);
const BLUE: Color = Color::Rgb(114, 193, 248);
const GREEN: Color = Color::Rgb(112, 201, 158);
const ORANGE: Color = Color::Rgb(255, 172, 124);
const VIEWS: &[&str] = &["Overview", "Scenario", "Requests", "Compare", "Help"];

struct Screen;
impl Screen {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(io::stdout(), EnterAlternateScreen)?;
        Ok(guard)
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), crossterm::cursor::Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

struct Session {
    scenario: Scenario,
    workload: Workload,
    fixture: Option<FixtureInfo>,
    key: Option<String>,
    last: Option<Run>,
    baseline: Option<Run>,
    arrivals: Option<pulse::arrival::ArrivalConfig>,
    task: Option<JoinHandle<Result<Run, pulse::engine::EngineError>>>,
    token: CancellationToken,
    updates: watch::Receiver<Live>,
    live: Live,
    graph: VecDeque<u64>,
    tab: usize,
    row: usize,
    exiting: bool,
    render: pulse::engine::TuiRender,
}
impl Session {
    fn start(&mut self) -> AppResult<()> {
        self.token = CancellationToken::new();
        let (tx, rx) = watch::channel(Live::default());
        let engine = Engine::new(
            self.scenario.clone(),
            self.workload.clone(),
            self.key.as_deref(),
            self.fixture.clone(),
        )?
        .interactive()
        .with_arrivals(self.arrivals)?;
        self.task = Some(tokio::spawn(engine.run(self.token.clone(), tx)));
        self.updates = rx;
        self.live = Live::default();
        self.graph.clear();
        self.render = pulse::engine::TuiRender::default();
        Ok(())
    }
    fn edit(&mut self, increase: bool) {
        let s = &mut self.scenario;
        let move_by = |value: usize, step: usize, low: usize, high: usize| {
            if increase {
                value.saturating_add(step).min(high)
            } else {
                value.saturating_sub(step).max(low)
            }
        };
        match self.row {
            0 => s.requests = move_by(s.requests, 4, 1, MAX_REQUESTS),
            1 => s.concurrency = move_by(s.concurrency, 1, 1, MAX_CONCURRENCY),
            2 => {
                s.max_tokens = move_by(
                    s.max_tokens as usize,
                    1,
                    1,
                    if self.fixture.is_some() { 24 } else { 32768 },
                ) as u32
            }
            3 => s.warmup = move_by(s.warmup, 1, 0, 1000),
            4 => s.timeout_ms = move_by(s.timeout_ms as usize, 250, 1, 300_000) as u64,
            _ => {}
        }
    }
}

pub async fn run(
    scenario: Scenario,
    workload: Workload,
    key: Option<String>,
    fixture: Option<FixtureInfo>,
    baseline: Option<Run>,
    arrivals: Option<pulse::arrival::ArrivalConfig>,
) -> AppResult<Run> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("--tui requires an interactive terminal; omit it for automation".into());
    }
    let (_, updates) = watch::channel(Live::default());
    let mut s = Session {
        scenario,
        workload,
        key,
        fixture,
        last: None,
        baseline,
        arrivals,
        task: None,
        token: CancellationToken::new(),
        updates,
        live: Live::default(),
        graph: VecDeque::with_capacity(96),
        tab: 0,
        row: 0,
        exiting: false,
        render: pulse::engine::TuiRender::default(),
    };
    let _screen = Screen::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.clear()?;
    s.start()?;
    s.loop_until_exit(&mut terminal).await?;
    s.last.take().ok_or_else(|| "no result produced".into())
}

impl Drop for Session {
    fn drop(&mut self) {
        self.token.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Session {
    async fn loop_until_exit(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ) -> AppResult<()> {
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let interrupt = tokio::signal::ctrl_c();
        tokio::pin!(interrupt);
        loop {
            self.live = self.updates.borrow_and_update().clone();
            if self.task.as_ref().is_some_and(JoinHandle::is_finished)
                && let Some(task) = self.task.take()
            {
                let mut run = task.await??;
                run.tui_render = Some(self.render.clone());
                self.last = Some(run);
            }
            if self.exiting && self.task.is_none() {
                return Ok(());
            }
            if self.task.is_some() && self.live.phase == "Measuring" {
                if self.graph.len() == 96 {
                    self.graph.pop_front();
                }
                self.graph
                    .push_back((self.live.fulfilled_rate * 100.0).max(0.0) as u64);
            }
            let frame_start = std::time::Instant::now();
            terminal.draw(|f| draw(f, self))?;
            if self.task.is_some() {
                self.render.frames += 1;
                self.render.total_ms += pulse::adapter::millis(frame_start.elapsed());
            }
            while event::poll(Duration::ZERO)? {
                let Event::Key(k) = event::read()? else {
                    continue;
                };
                if k.kind == KeyEventKind::Release {
                    continue;
                }
                match k.code {
                    KeyCode::Char('q') | KeyCode::Esc => {
                        self.exiting = true;
                        self.token.cancel();
                    }
                    KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                        self.exiting = true;
                        self.token.cancel();
                    }
                    KeyCode::Char('x') => self.token.cancel(),
                    KeyCode::Char('r') if self.task.is_none() => {
                        if self.last.is_some() {
                            self.baseline = self.last.take();
                        }
                        self.tab = 0;
                        self.start()?;
                    }
                    KeyCode::Tab | KeyCode::Right => self.tab = (self.tab + 1) % VIEWS.len(),
                    KeyCode::BackTab | KeyCode::Left => {
                        self.tab = (self.tab + VIEWS.len() - 1) % VIEWS.len()
                    }
                    KeyCode::Char(c @ '1'..='5') => self.tab = (c as u8 - b'1') as usize,
                    KeyCode::Char('?') => self.tab = 4,
                    KeyCode::Up if self.tab == 1 => self.row = self.row.saturating_sub(1),
                    KeyCode::Down if self.tab == 1 => self.row = (self.row + 1).min(4),
                    KeyCode::Char('+' | '=') if self.tab == 1 && self.task.is_none() => {
                        self.edit(true)
                    }
                    KeyCode::Char('-') if self.tab == 1 && self.task.is_none() => self.edit(false),
                    _ => {}
                }
            }
            tokio::select! {
                _ = tick.tick() => {}
                result = &mut interrupt, if !self.exiting => {
                    result?;
                    self.exiting = true;
                    self.token.cancel();
                }
            }
        }
    }
}

fn section(title: &str) -> Block<'_> {
    Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(MUTED),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER))
}

fn draw(frame: &mut Frame, s: &Session) {
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::default().bg(PAPER).fg(INK)),
        area,
    );
    if area.width < 48 || area.height < 12 {
        frame.render_widget(
            Paragraph::new(format!(
                "Pulse / {}\n{}/{} done\nResize to 48×12 • q exits",
                s.live.phase,
                s.live.completed + s.live.failed + s.live.cancelled,
                s.scenario.requests
            ))
            .wrap(Wrap { trim: false }),
            area,
        );
        return;
    }
    let [header, tabs, body, foot] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Min(6),
        Constraint::Length(1),
    ])
    .areas(area);
    let provenance = if s.fixture.is_some() {
        "SYNTHETIC FIXTURE"
    } else {
        "MEASURED ENDPOINT"
    };
    let head = Line::from(vec![
        Span::styled(
            " PULSE ",
            Style::default()
                .bg(BLUE)
                .fg(PAPER)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {provenance}"),
            Style::default().fg(if s.fixture.is_some() { ORANGE } else { GREEN }),
        ),
        Span::raw(format!(
            "   {:?} / {}",
            s.scenario.backend, s.scenario.model
        )),
    ]);
    frame.render_widget(Paragraph::new(head), header);
    frame.render_widget(
        Tabs::new(
            VIEWS
                .iter()
                .enumerate()
                .map(|(i, name)| format!("{} {name}", i + 1)),
        )
        .select(s.tab)
        .style(Style::default().fg(MUTED))
        .highlight_style(Style::default().fg(BLUE).add_modifier(Modifier::BOLD)),
        tabs,
    );
    match s.tab {
        0 => overview(frame, body, s),
        1 => scenario(frame, body, s),
        2 => requests(frame, body, s),
        3 => comparison(frame, body, s),
        _ => help(frame, body),
    }
    frame.render_widget(
        Paragraph::new(" ←/→ tabs   r run again   x cancel   q exit   ? help")
            .style(Style::default().fg(MUTED)),
        foot,
    );
}

pub(crate) fn capacity_view(c: &pulse::capacity::Capacity) -> AppResult<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(
            "--tui requires an interactive terminal; the capacity reports were already saved"
                .into(),
        );
    }
    let _screen = Screen::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.clear()?;
    let mut offset = 0usize;
    loop {
        terminal.draw(|frame| draw_capacity(frame, c, offset))?;
        if event::poll(Duration::from_millis(150))?
            && let Event::Key(k) = event::read()?
            && k.kind != KeyEventKind::Release
        {
            match k.code {
                KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                KeyCode::Down => offset = (offset + 1).min(c.points.len().saturating_sub(1)),
                KeyCode::Up => offset = offset.saturating_sub(1),
                KeyCode::Home => offset = 0,
                _ => {}
            }
        }
    }
}

fn draw_capacity(frame: &mut Frame, c: &pulse::capacity::Capacity, offset: usize) {
    use pulse::capacity::{SaturationOutcome, Verdict};
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::default().bg(PAPER).fg(INK)),
        area,
    );
    if area.width < 65 || area.height < 20 {
        frame.render_widget(
            Paragraph::new("PULSE / Capacity\nResize to 65 x 20 or press q."),
            area,
        );
        return;
    }
    let [header, decision, main, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(6),
        Constraint::Min(8),
        Constraint::Length(3),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled(
                    " PULSE ",
                    Style::default()
                        .fg(PAPER)
                        .bg(BLUE)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("   CAPACITY DISCOVERY"),
            ]),
            Line::styled(
                format!(
                    " {:?} / {}   |   {}",
                    c.backend,
                    c.model,
                    report::label(c.provenance)
                ),
                Style::default().fg(MUTED),
            ),
        ]),
        header,
    );
    let level = |n: Option<usize>| n.map_or_else(|| "none".into(), |n| format!("c={n}"));
    let recommendation_note = c.recommendation_note.as_deref().map_or_else(
        || "Legacy report: experimental eligibility is not recorded.".into(),
        |s| {
            s.chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect::<String>()
        },
    );
    let recommended = c.recommendation_note.as_ref().and(c.recommended);
    let (plateau, tint) = match c.saturation.map(|s| s.outcome) {
        Some(SaturationOutcome::Observed { concurrency }) => (
            format!("Observed plateau from c={concurrency}; hardware cause not established"),
            ORANGE,
        ),
        Some(SaturationOutcome::Indeterminate { .. }) => (
            "Saturation indeterminate (see report for reason)".into(),
            MUTED,
        ),
        None => ("Saturation not evaluated in this report".into(), MUTED),
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(
                format!(
                    " Recommended: {}    First SLO failure: {}",
                    level(recommended),
                    level(c.first_failure)
                ),
                Style::default().fg(if recommended.is_some() { GREEN } else { ORANGE }),
            ),
            Line::raw(format!(
                " Peak req/s: {}    Peak goodput: {}    Tested points only",
                level(c.best_throughput),
                level(c.best_goodput)
            )),
            Line::styled(format!(" {plateau}"), Style::default().fg(tint)),
            Line::styled(
                format!(" {recommendation_note}"),
                Style::default().fg(MUTED),
            ),
        ])
        .block(section("Operating decision")),
        decision,
    );

    let wide = area.width >= 120;
    let (table, plots) = if wide {
        let [table, plots] =
            Layout::horizontal([Constraint::Percentage(69), Constraint::Percentage(31)])
                .areas(main);
        (
            table,
            Some(Layout::vertical([Constraint::Ratio(1, 3); 3]).areas::<3>(plots)),
        )
    } else if main.height >= 11 {
        let [plots, table] =
            Layout::vertical([Constraint::Length(4), Constraint::Min(7)]).areas(main);
        (
            table,
            Some(Layout::horizontal([Constraint::Ratio(1, 3); 3]).areas::<3>(plots)),
        )
    } else {
        (main, None)
    };
    const VIOLET: Color = Color::Rgb(192, 166, 255);
    if let Some([throughput, goodput, latency]) = plots {
        capacity_plot(frame, throughput, "Throughput req/s", BLUE, c, |p| {
            (p.slo.verdict != Verdict::NotEvaluable).then_some(p.successful_per_second)
        });
        capacity_plot(frame, goodput, "Goodput req/s", GREEN, c, |p| p.slo.goodput);
        capacity_plot(frame, latency, "P95 latency ms", VIOLET, c, |p| {
            p.latency_p95_ms
        });
    }

    let headers = [
        "Cfg C",
        "Peak C",
        "Req/s",
        "P95 ms",
        "Goodput",
        "SLO %",
        "Full/plan",
        "SLO",
    ];
    let rows = c.points.iter().skip(offset).map(|p| {
        let (status, color) = match p.slo.verdict {
            Verdict::Pass => ("Pass", GREEN),
            Verdict::Fail => ("Fail", ORANGE),
            Verdict::NotEvaluable => ("N/A", MUTED),
        };
        let (peaks, size) = p.coverage.as_ref().map_or_else(
            || ("n/a".into(), "n/a".into()),
            |v| {
                let peak = if v.peak_min == v.peak_max {
                    v.peak_min.to_string()
                } else {
                    format!("{}-{}", v.peak_min, v.peak_max)
                };
                (peak, format!("{}/{}", v.full_load_repeats, v.expected))
            },
        );
        let marker = if recommended == Some(p.concurrency) {
            "*"
        } else {
            ""
        };
        Row::new([
            Span::styled(
                format!("{}{marker}", p.concurrency),
                Style::default().fg(INK),
            ),
            Span::styled(
                peaks,
                Style::default().fg(
                    if p.coverage
                        .as_ref()
                        .is_some_and(|v| v.full_load_repeats < v.expected)
                    {
                        ORANGE
                    } else {
                        MUTED
                    },
                ),
            ),
            Span::styled(
                format!("{:.2}", p.successful_per_second),
                Style::default().fg(BLUE),
            ),
            Span::styled(
                report::display(p.latency_p95_ms),
                Style::default().fg(VIOLET),
            ),
            Span::styled(report::display(p.slo.goodput), Style::default().fg(GREEN)),
            Span::raw(report::display(p.slo.compliance.map(|x| x * 100.))),
            Span::styled(size, Style::default().fg(MUTED)),
            Span::styled(status, Style::default().fg(color)),
        ])
    });
    let widths = if table.width >= 80 {
        [7, 9, 10, 10, 10, 8, 10]
    } else {
        [5, 7, 7, 8, 7, 6, 9]
    };
    let widths = widths
        .map(Constraint::Length)
        .into_iter()
        .chain([Constraint::Min(6)]);
    frame.render_widget(
        Table::new(rows, widths)
            .header(
                Row::new(headers).style(Style::default().fg(MUTED).add_modifier(Modifier::BOLD)),
            )
            .block(section("Closed-loop sweep / run medians")),
        table,
    );
    let note = c.points.get(offset).map_or_else(
        || "No measured points".into(),
        |p| {
            let at = p.concurrency;
            match p.repeat_statistics.as_ref().map(|s| &s.throughput) {
                Some(stats) => match &stats.confidence95 {
                    Some(ci) => format!(
                        "c={at} throughput mean 95% CI: {:.2}..{:.2} req/s (conditional)",
                        ci.lower, ci.upper
                    ),
                    None => format!("c={at} uncertainty: {}", stats.evidence.label()),
                },
                None => format!("c={at} uncertainty: not recorded in this report"),
            }
        },
    );
    let load_detail = c.points.get(offset).map_or_else(
        || "No recorded load".into(),
        |p| {
            p.coverage.as_ref().map_or_else(
                || format!("c={} load evidence: not recorded", p.concurrency),
                |v| {
                    format!(
                        "c={}  Dispatched {}/{}   Complete {}/{} repeats",
                        p.concurrency, v.dispatched, v.scheduled, v.complete, v.expected
                    )
                },
            )
        },
    );
    frame.render_widget(
        Paragraph::new(vec![
            Line::raw(format!(" {load_detail}")),
            Line::raw(format!(" {note}")),
            Line::raw(" Up/Down scroll   Esc/q close   |   * recommended   capacity.html"),
        ])
        .style(Style::default().fg(MUTED)),
        foot,
    );
}

fn capacity_plot(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    color: Color,
    c: &pulse::capacity::Capacity,
    value: fn(&pulse::capacity::Point) -> Option<f64>,
) {
    let values: Option<Vec<_>> = c
        .points
        .iter()
        .map(|p| {
            value(p)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| (v * 100.0) as u64)
        })
        .collect();
    if let Some(data) = values.filter(|v| !v.is_empty()) {
        frame.render_widget(
            Sparkline::default()
                .data(&data)
                .style(Style::default().fg(color))
                .block(section(title)),
            area,
        );
    } else {
        frame.render_widget(
            Paragraph::new("N/A (see table)")
                .style(Style::default().fg(MUTED))
                .block(section(title)),
            area,
        );
    }
}

#[cfg(test)]
mod capacity_view_tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn report_view_shows_effective_concurrency_and_withholds_legacy_recommendation() {
        let mut document = serde_json::json!({
            "schema": 1,
            "pulse_version": "1.2.0",
            "model": "fixture",
            "backend": "openai",
            "provenance": "synthetic_fixture",
            "objectives": {"max_end_to_end_ms": 200.0},
            "points": [{
                "concurrency": 8, "successful_per_second": 3.0,
                "latency_p95_ms": 100.0, "elapsed_ms": 1000.0, "succeeded": 3, "failed": 0,
                "slo": {"verdict": "pass", "settled": 3, "compliant": 3, "first_content_missing": 0,
                    "compliance": 1.0, "goodput": 3.0, "reasons": []},
            }],
            "best_throughput": 8, "best_goodput": 8, "recommended": 8, "interrupted": false, "repeats": 1
        });
        let render = |data: &serde_json::Value, width, height| {
            let study = serde_json::from_value(data.clone()).unwrap();
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| draw_capacity(f, &study, 0)).unwrap();
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        let legacy = render(&document, 80, 24);
        assert!(legacy.contains("Recommended: none"));
        assert!(legacy.contains("load evidence: not recorded"));

        document["points"][0]["coverage"] = serde_json::json!({
            "scheduled": 3, "dispatched": 3, "peak_min": 3, "peak_max": 3, "complete": 1, "expected": 1, "full_load_repeats": 0
        });
        document["recommended"] = serde_json::Value::Null;
        document["recommendation_note"] =
            serde_json::json!("Configured concurrency was not reached.");
        for (width, height) in [(80, 24), (100, 30), (120, 40), (160, 50)] {
            let view = render(&document, width, height);
            for label in [
                "Cfg C",
                "Peak C",
                "Full/plan",
                "Dispatched 3/3",
                "Complete 1/1",
                "Configured concurrency was not reached.",
            ] {
                assert!(view.contains(label), "{width}x{height}: missing {label}");
            }
        }
    }
}

fn overview(frame: &mut Frame, area: Rect, s: &Session) {
    let [progress, kpis, body] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(4),
        Constraint::Min(4),
    ])
    .areas(area);
    let l = &s.live;
    let past = s.last.as_ref().filter(|_| s.task.is_none());
    let planned = past.map_or(s.scenario.requests, |r| r.scenario.requests);
    let settled = l.completed + l.failed + l.cancelled;
    let ratio = (settled as f64 / planned.max(1) as f64).clamp(0., 1.);
    let phase = if l.phase.is_empty() {
        "Connecting"
    } else {
        l.phase
    };
    let colour = if l.failed > 0 { ORANGE } else { GREEN };
    frame.render_widget(
        Gauge::default()
            .block(section(if s.arrivals.is_some() {
                "Run / open-loop"
            } else {
                "Run / closed-loop"
            }))
            .ratio(ratio)
            .gauge_style(Style::default().fg(colour))
            .label(format!(
                "{phase}   {settled}/{planned} settled   {} active   {} failed",
                l.active.len(),
                l.failed
            )),
        progress,
    );
    let data = [
        ("Completed", format!("{}/{}", l.completed, planned)),
        ("Successful req/s", format!("{:.2}", l.fulfilled_rate)),
        ("Output token/s", report::display(l.output_rate)),
        (
            "Latency p95 ms",
            report::display(l.latency_ms.as_ref().map(|p| p.p95)),
        ),
    ];
    let n = if kpis.width >= 72 { 4 } else { 2 };
    let tiles = Layout::horizontal(vec![Constraint::Ratio(1, n as u32); n]).split(kpis);
    for ((title, value), tile) in data.into_iter().zip(tiles.iter()) {
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(" {value}"),
                Style::default().fg(BLUE).add_modifier(Modifier::BOLD),
            ))
            .block(section(title)),
            *tile,
        );
    }
    let panels = if body.width >= 90 {
        Layout::horizontal([Constraint::Ratio(53, 100), Constraint::Ratio(47, 100)]).split(body)
    } else {
        Layout::vertical([Constraint::Length(7), Constraint::Min(3)]).split(body)
    };
    let pcts = |name: &str, q: &Option<pulse::metrics::Percentiles>| {
        let v = |p: fn(&pulse::metrics::Percentiles) -> f64| report::display(q.as_ref().map(p));
        format!(
            "{name:<14} {:>7} {:>7} {:>7} {:>7}",
            v(|p| p.p50),
            v(|p| p.p90),
            v(|p| p.p95),
            v(|p| p.p99)
        )
    };
    let note = if let Some(error) = l.last_errors.back() {
        format!("Last failure: {error}")
    } else {
        "No failures observed".to_string()
    };
    let lines = vec![
        Line::styled(
            format!(
                "{:<14} {:>7} {:>7} {:>7} {:>7}",
                "Milliseconds", "p50", "p90", "p95", "p99"
            ),
            Style::default().fg(MUTED),
        ),
        Line::raw(pcts("End-to-end", &l.latency_ms)),
        Line::raw(pcts("First content", &l.first_content_ms)),
        Line::raw(pcts("Content gap", &l.gaps_ms)),
        Line::styled(
            note,
            Style::default().fg(if l.failed > 0 { ORANGE } else { MUTED }),
        ),
    ];
    frame.render_widget(
        Paragraph::new(lines).block(section("Client latencies")),
        panels[0],
    );
    let rates: Vec<_> = s.graph.iter().copied().collect();
    if rates.is_empty() {
        frame.render_widget(
            Paragraph::new("Awaiting the first settled request.")
                .style(Style::default().fg(MUTED))
                .block(section("Throughput / trend")),
            panels[1],
        );
    } else {
        frame.render_widget(
            Sparkline::default()
                .block(section("Cumulative successful req/s"))
                .data(&rates)
                .style(Style::default().fg(BLUE)),
            panels[1],
        );
    }
}

fn scenario(frame: &mut Frame, area: Rect, s: &Session) {
    let fixture = s.fixture.as_ref().map_or_else(
        || "Network endpoint".into(),
        |f| {
            format!(
                "Loopback fixture · {} · {} slots · {} ms initial / {} ms gap",
                f.behavior, f.slots, f.first_ms, f.gap_ms
            )
        },
    );
    let fields = [
        ("Requests", s.scenario.requests.to_string()),
        ("Concurrency", s.scenario.concurrency.to_string()),
        ("Max tokens", s.scenario.max_tokens.to_string()),
        ("Warm-up", s.scenario.warmup.to_string()),
        ("Timeout (ms)", s.scenario.timeout_ms.to_string()),
    ];
    let mut lines = vec![
        Line::styled(fixture, Style::default().fg(BLUE)),
        Line::raw(s.scenario.endpoint.as_str()),
        Line::raw(format!(
            "Workload: {} prompt(s) · {}–{} bytes · seed {:?} · temperature {}",
            s.workload.info.prompts,
            s.workload.info.min_utf8_bytes,
            s.workload.info.max_utf8_bytes,
            s.scenario.seed,
            s.scenario.temperature
        )),
        Line::raw(""),
    ];
    for (i, (key, val)) in fields.iter().enumerate() {
        let style = if i == s.row {
            Style::default().fg(GREEN).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(INK)
        };
        lines.push(Line::styled(
            format!("{}  {key:<16} {val}", if i == s.row { "›" } else { " " }),
            style,
        ));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        if s.task.is_some() {
            "Running: stop or wait before editing."
        } else {
            "↑/↓ choose field   +/− change value   r run this scenario"
        },
        Style::default().fg(MUTED),
    ));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(section("Scenario and backend")),
        area,
    );
}

fn requests(frame: &mut Frame, area: Rect, s: &Session) {
    if let Some(run) = s.last.as_ref().filter(|_| s.task.is_none()) {
        let header = Row::new([
            "ID",
            "Scheduled",
            "Dispatch",
            "First",
            "Service",
            "Output",
            "Outcome",
        ]);
        let rows = run.requests.iter().rev().take(24).map(|p| {
            Row::new([
                format!("#{}", p.id + 1),
                report::display(p.timing.as_ref().and_then(|t| t.scheduled_ms)),
                report::display(p.timing.as_ref().map(|t| t.dispatch_ms)),
                report::display(p.first_content_ms),
                format!("{:.1}", p.elapsed_ms),
                p.output_tokens.map_or("n/a".into(), |n| n.to_string()),
                p.fault.as_ref().map_or("OK".into(), ToString::to_string),
            ])
            .style(Style::default().fg(if p.fault.is_some() { ORANGE } else { INK }))
        });
        frame.render_widget(
            Table::new(
                rows,
                [
                    Constraint::Length(7),
                    Constraint::Length(10),
                    Constraint::Length(10),
                    Constraint::Length(8),
                    Constraint::Length(8),
                    Constraint::Length(8),
                    Constraint::Min(12),
                ],
            )
            .header(header.style(Style::default().fg(BLUE)))
            .block(section("Recent request timeline / ms")),
            area,
        );
        return;
    }
    let split = Layout::default()
        .direction(if area.width >= 80 {
            Direction::Horizontal
        } else {
            Direction::Vertical
        })
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);
    let inflight: Vec<_> = s
        .live
        .active
        .iter()
        .map(|n| ListItem::new(format!("#{:04}  awaiting terminal event", n + 1)))
        .collect();
    let errors: Vec<_> = s
        .live
        .last_errors
        .iter()
        .rev()
        .map(|error| ListItem::new(error.as_str()).style(Style::default().fg(ORANGE)))
        .collect();
    frame.render_widget(
        List::new(if inflight.is_empty() {
            vec![ListItem::new("No active requests")]
        } else {
            inflight
        })
        .block(section(&format!("In-flight · {}", s.live.active.len()))),
        split[0],
    );
    frame.render_widget(
        List::new(if errors.is_empty() {
            vec![ListItem::new("No errors observed")]
        } else {
            errors
        })
        .block(section("Recent failures")),
        split[1],
    );
}

fn comparison(frame: &mut Frame, area: Rect, s: &Session) {
    let Some((a, b)) = s.baseline.as_ref().zip(s.last.as_ref()) else {
        frame.render_widget(
            Paragraph::new("Complete two runs here, or open with --baseline run.json.")
                .wrap(Wrap { trim: false })
                .block(section("Compare")),
            area,
        );
        return;
    };
    let Ok(data) = report::compare(a, b) else {
        frame.render_widget(
            Paragraph::new("Cannot compare synthetic fixtures to measured endpoints.")
                .wrap(Wrap { trim: false })
                .block(section("Compare")),
            area,
        );
        return;
    };
    let [caption, table, notes] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(6),
        Constraint::Length(data.caveats.len().min(4) as u16),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(format!(
            " A: {:?} c{}  →  B: {:?} c{}",
            a.scenario.backend, a.scenario.concurrency, b.scenario.backend, b.scenario.concurrency
        )),
        caption,
    );
    frame.render_widget(
        Table::new(
            data.lines.into_iter().map(|(name, a, b)| {
                Row::new([
                    name.to_owned(),
                    report::display(a),
                    report::display(b),
                    report::display(report::delta(a, b)),
                ])
            }),
            [
                Constraint::Percentage(46),
                Constraint::Percentage(18),
                Constraint::Percentage(18),
                Constraint::Percentage(18),
            ],
        )
        .header(Row::new(["Metric", "A", "B", "Δ %"]).style(Style::default().fg(BLUE)))
        .block(section("Result A / B")),
        table,
    );
    frame.render_widget(
        Paragraph::new(data.caveats.join("\n"))
            .style(Style::default().fg(MUTED))
            .wrap(Wrap { trim: false }),
        notes,
    );
}
fn help(frame: &mut Frame, area: Rect) {
    frame.render_widget(
        Paragraph::new(concat!(
            "1–5 or ←/→   Switch view\n",
            "↑/↓ and +/−  Change scenario fields while idle\n",
            "r            Rerun; the previous result becomes the comparison baseline\n",
            "x            Cancel outstanding requests without exiting\n",
            "q / Esc      Exit; an active run is cancelled first\n\n",
            "First content is an HTTP arrival measurement, not true TTFT.\n",
            "The sparkline shows cumulative successful requests per second.\n",
            "A simulation uses a synthetic fixture; it is not model performance."
        ))
        .block(section("Keys and measurement notes"))
        .wrap(Wrap { trim: false }),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulse::config::Backend;
    use ratatui::backend::TestBackend;
    #[test]
    fn responsive_dashboard_keeps_main_surfaces_readable() {
        for (width, height) in [(80, 24), (100, 30), (120, 40), (160, 50)] {
            let (_, updates) = watch::channel(Live::default());
            let s = Session {
                scenario: Scenario {
                    backend: Backend::Openai,
                    endpoint: "http://127.0.0.1:8080/v1/chat/completions".into(),
                    model: "fixture".into(),
                    requests: 20,
                    concurrency: 4,
                    warmup: 1,
                    max_tokens: 8,
                    temperature: 0.,
                    seed: Some(1),
                    timeout_ms: 1000,
                    include_usage: true,
                },
                workload: Workload::new(vec!["fixture prompt".into()]).unwrap(),
                fixture: None,
                key: None,
                last: None,
                baseline: None,
                arrivals: None,
                task: None,
                token: CancellationToken::new(),
                updates,
                live: Live {
                    phase: "Measuring",
                    started: 8,
                    completed: 3,
                    active: vec![3, 4],
                    ..Default::default()
                },
                graph: VecDeque::from([400, 420]),
                tab: 0,
                row: 0,
                exiting: false,
                render: pulse::engine::TuiRender::default(),
            };
            let mut t = Terminal::new(TestBackend::new(width, height)).unwrap();
            t.draw(|f| draw(f, &s)).unwrap();
            let text: String = t
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|x| x.symbol())
                .collect();
            for label in [
                "PULSE",
                "Run / closed-loop",
                "Client latencies",
                "First content",
                "Cumulative successful req/s",
            ] {
                assert!(text.contains(label), "{width}x{height}: missing {label}");
            }
        }
    }
}
