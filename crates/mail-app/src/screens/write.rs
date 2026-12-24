//! The mail being written.
use crate::{
    app::{App, Shown, Writing},
    ui::{self, *},
    with,
};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, Key},
    reactive::Signal,
    scene::Insets,
};

const WIDTH: f32 = 700.;

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let content = switch_or_none(
            with!([app] move || app.writing.get()),
            with!([app] move |writing, cx| writing.map(|Shown(writing)| content(&app, &writing, cx))),
        );
        let shown = with!([app] move || app.writing.with(Option::is_some));
        ui::dialog("Écrire un mail", WIDTH, cx, shown, with!([app] move || app.stop_writing()), content)
    })
}

fn content(app: &App, writing: &Writing, cx: &mut Context) -> View {
    let field = |label: &str, value: &Signal<String>| {
        text_input(label, value.clone()).apply(bare_field).text_size(14.).flex_grow(1.).flex_basis(0.).min_w(0.)
    };
    let line = |label: &str, field: View| {
        row()
            .w_full()
            .h(44.)
            .px(20.)
            .gap(12.)
            .shrink_0()
            .items_center()
            .border_edges(Insets { bottom: 1., ..Default::default() })
            .border_color(LINE)
            .child(text(label.to_owned()).w(44.).shrink_0().text_size(13.).text_color(FAINT))
            .child(field)
    };
    let (mut to, subject) = (field("À", &writing.to), field("Objet", &writing.subject));
    let mut body = text_area("Texte du mail", writing.body.clone())
        .apply(bare_field)
        .w_full()
        .h(330.)
        .px(20.)
        .py(16.)
        .text_size(14.5)
        .line_height(23.)
        .text_wrap(true);
    match writing.is_addressed() {
        true => body = focused(body, writing.caret(), cx),
        false => to = focused(to, 0, cx),
    }
    let keys_down = with!([app] move |event: &mut EventContext| {
        if let InputEvent::KeyDown { key: Key::Enter, modifiers, repeat: false } = &event.event
            && modifiers.control
        {
            event.prevent_default();
            event.stop_propagation();
            app.send();
        }
    });
    let top = row()
        .w_full()
        .h(48.)
        .pl(20.)
        .pr(10.)
        .shrink_0()
        .items_center()
        .child(filling(text(writing.title).text_size(14.).font_weight(600)))
        .child(icon_button(
            icon(Icon::X, 16., MUTED),
            "Fermer",
            "Fermer et garder le brouillon (Échap)",
            with!([app] move || app.stop_writing()),
        ));
    let bottom = row()
        .w_full()
        .p(14.)
        .gap(10.)
        .shrink_0()
        .items_center()
        .border_edges(Insets { top: 1., ..Default::default() })
        .border_color(BORDER)
        .child(primary(Some(Icon::Send), "Envoyer").on_click(with!([app] move || app.send())))
        .child(keys("Ctrl Entrée"))
        .child(filling(problem(&writing.problem)))
        .child(quiet(None, "Abandonner").on_click(with!([app] move || app.drop_writing())));
    column()
        .w_full()
        .items_stretch()
        .on_event(keys_down)
        .child(top)
        .child(line("À", to))
        .child(line("Objet", subject))
        .child(body)
        .child(bottom)
}
