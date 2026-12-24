//! The mail being written.
use crate::{
    app::{App, Shown, Writing},
    ui::{self, *},
    with,
};
use zgx::{
    compose::{menu, menu_item, prelude::*},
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
        .when(app.several(), |view| view.child(line("De", sender(app, writing))))
        .child(line("À", to))
        .child(line("Objet", subject))
        .child(body)
        .child(bottom)
}

/// The address it leaves from, and the way to take another. An answer leaves
/// from the one that has the mail.
fn sender(app: &App, writing: &Writing) -> View {
    let from = writing.from.clone();
    let address = with!([app, from] move || {
        let line = app.lines.iter().find(|line| line.number == from.get());
        line.map(|line| line.owner.address.clone()).unwrap_or_default()
    });
    let address = text_signal(address).text_size(14.);
    if writing.is_answer() {
        return filling(address);
    }
    let app = app.clone();
    component(move |cx| {
        let open = cx.state(false);
        let anchor = plain("Choisir l'adresse d'envoi")
            .gap(6.)
            .items_center()
            .child(address)
            .child(icon(Icon::Down, 14., MUTED))
            .on_click(on_or_off(&open));
        let choice = |line: &std::rc::Rc<crate::app::Line>| {
            let number = line.number;
            menu_item(line.owner.address.clone()).on_click(with!([from] move || {
                from.set(number);
            }))
        };
        menu("Adresse d'envoi", open, anchor)
            .bg(BACKGROUND)
            .border_1()
            .border_color(EDGE)
            .rounded(8.)
            .children(app.lines.iter().map(choice).collect::<Vec<_>>())
    })
}
