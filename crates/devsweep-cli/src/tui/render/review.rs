use super::theme::panel_block;
use crate::tui::{app::App, shell::ModeId};
use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    text::Line,
    widgets::{Paragraph, Wrap},
};

pub(super) fn render(frame: &mut Frame<'_>, app: &App) {
    let tr = |en, zh| app.review_text(en, zh);
    let (title, keys, focus) = if app.review.history {
        (
            tr("Cumulative history", "累计记录"),
            tr("t Refresh", "t 刷新"),
            String::new(),
        )
    } else {
        match app.shell.active {
            ModeId::Clean => (
                tr("AI review", "AI 审阅"),
                tr(
                    "v Provider  d Class  s Scan\nb Bundles  p Review selected",
                    "v 提供方  d 类别  s 扫描\nb 恢复包  p 审阅所选项",
                ),
                {
                    let (provider, class) = app.review.controls.selection();
                    format!("{} / {}", provider.as_str(), class.as_str())
                },
            ),
            ModeId::Software => (
                tr("Software actions", "软件操作"),
                tr(
                    "u Updates  s Startup  l Leftovers\np Review selected",
                    "u 更新  s 启动项  l 卸载残留\np 审阅所选项",
                ),
                String::new(),
            ),
            ModeId::Analyze => (
                tr("Analyze actions", "分析操作"),
                tr(
                    "l Largest files   r Reveal\nSpace Mark   p Preview trash",
                    "l 最大文件   r 在文件资源管理器中显示\n空格 标记   p 预览回收站计划",
                ),
                app.analyze
                    .focused_node()
                    .map(|n| {
                        format!(
                            "{} #{} {}   {} {}",
                            if app.review.nodes.contains(&n.id) {
                                "[x]"
                            } else {
                                "[ ]"
                            },
                            n.id,
                            n.name,
                            tr("Marked", "已标记"),
                            app.review.nodes.len()
                        )
                    })
                    .unwrap_or_else(|| {
                        tr("Scan with s on the Analyze page.", "返回分析页按 s 扫描。").into()
                    }),
            ),
            ModeId::Optimize => (
                tr("Optimize batch", "优化批次"),
                tr("Space Mark   p Preview batch", "空格 标记   p 预览批次"),
                app.review
                    .focused_batch_entry()
                    .map(|e| {
                        format!(
                            "{} {}   {}: {}",
                            if e.action_class
                                != devsweep_core::optimize::MaintenanceActionClass::Execute
                            {
                                tr("Read-only", "只读")
                            } else if app.review.operations.iter().any(|id| id == e.id) {
                                "[x]"
                            } else {
                                "[ ]"
                            },
                            e.id,
                            tr("Marked", "已标记"),
                            app.review.operations.len()
                        )
                    })
                    .unwrap_or_default(),
            ),
            _ => (
                tr("Status actions", "状态操作"),
                tr(
                    "p Review process termination\nw Review keep-awake start/stop",
                    "p 审阅结束进程\nw 审阅开始或停止保持唤醒",
                ),
                app.status
                    .sorted_processes()
                    .get(app.status.cursor)
                    .map(|r| {
                        let protection = if devsweep_core::status::protected_process_class(&r.name)
                            .is_some()
                            || r.pid == std::process::id()
                        {
                            tr(" · Protected", " · 受保护")
                        } else {
                            ""
                        };
                        format!("PID {}   {}{protection}", r.pid, r.name)
                    })
                    .unwrap_or_default(),
            ),
        }
    };
    let focus = crate::tui::display::sanitize_display_text(&focus);
    let [head, body, footer] = Layout::vertical([
        Constraint::Length(6),
        Constraint::Min(2),
        Constraint::Length(3),
    ])
    .areas(frame.area());
    frame.render_widget(
        Paragraph::new(format!("{keys}\n{focus}"))
            .wrap(Wrap { trim: false })
            .block(panel_block(title)),
        head,
    );
    let rows = &app.review.output.rows;
    let first = app.review.controls.cursor.saturating_sub(2);
    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate().skip(first).take(5) {
        let mark = if index == app.review.controls.cursor {
            ">"
        } else {
            " "
        };
        lines.push(Line::from(format!(
            "{mark} [{}/{}] {}",
            index + 1,
            rows.len(),
            crate::tui::display::sanitize_display_text(&row.label)
        )));
    }
    lines.extend(
        app.review
            .output
            .lines
            .iter()
            .map(|s| Line::from(crate::tui::display::sanitize_display_text(s))),
    );
    if let Some(digest) = &app.review.output.digest {
        lines.push(Line::from(digest.as_str()));
    }
    if app.review.pending.is_some() {
        lines.push(Line::from(tr("Working…", "处理中…")));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((app.review.scroll, 0))
            .wrap(Wrap { trim: false })
            .block(panel_block(tr("Review and results", "审阅与结果"))),
        body,
    );
    let prompt = if app.review.preview_id.is_some() {
        tr("Y Confirm reviewed action", "Y 确认已审阅操作")
    } else {
        ""
    };
    frame.render_widget(
        Paragraph::new(format!(
            "{prompt}\n{}",
            tr(
                "↑↓ Focus   PgUp/PgDn Scroll   Esc Back",
                "↑↓ 焦点   PgUp/PgDn 滚动   Esc 返回"
            )
        ))
        .wrap(Wrap { trim: false }),
        footer,
    );
}
