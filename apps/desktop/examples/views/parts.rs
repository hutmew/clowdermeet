//! Parts of the app that stand on no page yet, or that a page shows in only one of their states.

use clowdermeet_desktop::ui::field::{LinesField, LongLine};
use clowdermeet_desktop::ui::words::transcript::{ask, lines};
use clowdermeet_protocol::{MAX_LINE_LENGTH, MAX_TERM_LENGTH, MAX_TERMS, TermsProblem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{AnyView, Context, Entity, div};

use super::*;

pub fn part() -> Part {
    let views: Vec<(&str, Change)> = vec![("parts-fields", |view| {
        view.alone = Some(|window, cx| cx.new(|cx| Fields::new(window, cx)).into());
    })];
    Part {
        start: || View::new(Prefill::default()),
        views,
    }
}

/// Something without the rest of the app around it.
pub struct Alone(pub AnyView);

impl Render for Alone {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        theme::page()
            .size_full()
            .child(div().size_full().overflow_y_scrollbar().child(
                // Between them the page can be seen.
                div().p(px(32.)).child(self.0.clone()),
            ))
    }
}

/// The two fields for longer texts: empty, full, and with something wrong.
struct Fields {
    lines: [Entity<LinesField>; 3],
    long: [Entity<LongLine>; 3],
}

impl Fields {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        const TERMS: &str =
            "参加者A\n田んぼの生き物図鑑\nアマガエル\nトノサマガエル\n用水路\nファシリテーション";
        const LONG: &str = "夜になると、田んぼのカエルの声が眠れないほど大きくて、窓を閉めてもまだ聞こえるんです。それで、子どものころに読んだ図鑑をもう一度開いてみたら、鳴き方がカエルの種類ごとに全部書いてありました。";
        let wrong = format!("{TERMS}\n<図鑑>");
        let lines = [
            ("terms-empty", ""),
            ("terms-full", TERMS),
            ("terms-wrong", &wrong),
        ];
        let lines = lines.map(|(id, text)| {
            let (name, hint, most) = (ask::TERMS, ask::TERMS_HINT, MAX_TERMS * MAX_TERM_LENGTH);
            LinesField::new(id, name, hint, most, text, window, cx)
        });
        let long = [
            ("line-empty", ""),
            ("line-full", LONG),
            ("line-late", "カエルの声が大きいんです。"),
        ];
        let long = long.map(|(id, text)| {
            let hint = lines::EMPTY_HINT;
            LongLine::new(id, lines::CORRECT, hint, MAX_LINE_LENGTH, text, window, cx)
        });
        lines[2].update(cx, |field, cx| {
            let problem = ask::terms_problem(TermsProblem::WrongSign);
            field.show_problem(Some(problem.into()), cx);
        });
        long[2].update(cx, |field, cx| {
            let problem = lines::somebody_was_quicker("帰るの声が大きいです。");
            field.show_problem(Some(problem.into()), cx);
        });
        Self { lines, long }
    }
}

impl Render for Fields {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let column = || div().flex().flex_col().gap(px(26.)).min_w_0();
        let is_narrow = theme::is_narrow(window);
        div()
            .flex()
            .gap(px(26.))
            .when(is_narrow, |this| this.flex_col())
            .child(column().flex_1().children(self.lines.clone()))
            .child(column().flex_1().children(self.long.clone()))
    }
}
