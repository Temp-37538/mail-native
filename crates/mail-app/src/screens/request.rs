//! A mail that an agent wants to send, for the person to accept or refuse.
use crate::{
    app::App,
    clock,
    ui::{self, *},
    with,
};
use mail_data::Request;
use zgx::{compose::prelude::*, scene::Insets};

const WIDTH: f32 = 680.;
const HEIGHT: f32 = 560.;

/// Over the list, as long as some wait: nothing opens by itself under the
/// pointer or the keys of the person.
pub fn waiting(app: &App) -> View {
    let count = with!([app] move || app.requests.with(Vec::len));
    switch_or_none(
        count,
        with!([app] move |count, _| {
            let label = match count {
                0 => return None,
                1 => "Un agent veut envoyer un mail".to_owned(),
                _ => format!("{count} mails d'agents à valider"),
            };
            let show = with!([app] move || {
                app.request.set(app.requests.with_untracked(|all| all.first().cloned()));
            });
            Some(
                row()
                    .w_full()
                    .h(44.)
                    .pl(20.)
                    .pr(8.)
                    .gap(10.)
                    .items_center()
                    .border_edges(Insets { top: 1., bottom: 1., ..Default::default() })
                    .border_color(BORDER)
                    .child(icon(Icon::Send, 15., TEXT))
                    .child(filling(text(label).text_size(13.).font_weight(500).truncate()))
                    .child(quiet(None, "Relire").on_click(show)),
            )
        }),
    )
    .w_full()
    .shrink_0()
}

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // It stays while the window goes.
        let last = cx.state(None::<Request>);
        cx.retain(app.runtime.effect(with!([app, last] move || {
            if let Some(now) = app.request.get() {
                last.set(Some(now));
            }
        })));
        let close = with!([app] move || {
            app.request.set(None);
        });
        let head = row()
            .w_full()
            .h(56.)
            .pl(28.)
            .pr(14.)
            .shrink_0()
            .items_center()
            .child(filling(text("Un agent veut envoyer ce mail").text_size(17.).font_weight(600)))
            .child(icon_button(icon(Icon::X, 16., MUTED), "Plus tard", "Plus tard (Échap)", close.clone()));
        let content = switch_or_none(
            with!([last] move || last.get()),
            with!([app] move |request, cx| {
                let request = request?;
                let from = app.line(request.id.account).map(|line| line.owner.address.clone()).unwrap_or_default();
                let mail = column()
                    .w_full()
                    .px(28.)
                    .pb(24.)
                    .items_stretch()
                    .child(line("De", &from))
                    .child(line("À", &request.draft.to))
                    .child(line("Objet", if request.draft.subject.trim().is_empty() { "(aucun)" } else { &request.draft.subject }))
                    .child(line("Demandé", &clock::long(request.date)))
                    .child(
                        text(request.draft.body.clone())
                            .mt(20.)
                            .text_size(14.)
                            .line_height(23.)
                            .text_wrap(true)
                            .selectable(true),
                    );
                Some(
                    scroll(cx.state(0.))
                        .scrollbar_style(edge_bar())
                        .w_full()
                        .flex_grow(1.)
                        .flex_basis(0.)
                        .min_h(0.)
                        .child(mail),
                )
            }),
        );
        let answers = row()
            .w_full()
            .px(28.)
            .py(16.)
            .gap(8.)
            .shrink_0()
            .items_center()
            .border_edges(Insets { top: 1., ..Default::default() })
            .border_color(BORDER)
            .child(filling(muted("Il ne part que si tu l'envoies.", 12.5).text_color(FAINT)))
            .child(quiet(None, "Refuser").on_click(with!([app] move || app.decide(false))))
            .child(primary(Some(Icon::Send), "Envoyer").on_click(with!([app] move || app.decide(true))));
        let content = column()
            .w_full()
            .h_full()
            .items_stretch()
            .child(head)
            .child(content.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.));
        let shown = with!([app] move || app.request.with(Option::is_some));
        ui::dialog("Un agent veut envoyer un mail", WIDTH, cx, shown, close, content.child(answers).h_full())
            .h(HEIGHT)
            .max_w_percent(90.)
            .max_h_percent(88.)
    })
}

/// What a mail has above its text, whole: a recipient cut would be missed.
fn line(name: &str, content: &str) -> View {
    row()
        .w_full()
        .py(10.)
        .gap(12.)
        .items_start()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(LINE)
        .child(muted(name, 13.).w(64.).shrink_0().line_height(20.))
        .child(filling(text(content.to_owned()).text_size(13.5).line_height(20.).text_wrap(true).selectable(true)))
}
