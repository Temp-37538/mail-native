//! The mail being written.
use super::{
    reader::{COLUMN, SIDE},
    sidebar::symbol_of,
    suggest::Suggestions,
};
use crate::{
    app::{App, Writing},
    menu::{Item, editing, under},
    motion::entering,
    ui::*,
    with,
};
use mail_data::text::{address_of, people};
use std::time::Duration;
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, Key},
    reactive::Signal,
    scene::Insets,
};

const TOP: f32 = 42.;
const LINE_HEIGHT: f32 = 44.;
const LABEL: f32 = 52.;

/// How many of them are named under the field.
const NAMED: usize = 12;

/// Who the mail goes to, when the « À » field alone may not show it: it is one
/// line, and what is past its edge is not seen.
fn goes_to(line: &str) -> Option<String> {
    let all: Vec<String> = people(line).filter_map(address_of).collect();
    match &all[..] {
        [] => None,
        [one] => (line.trim().trim_end_matches(',').to_lowercase() != *one).then(|| format!("Part à {one}")),
        _ => {
            let named = all.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
            let more = all.len().saturating_sub(NAMED);
            let end = if more > 0 { format!(" et {more} de plus") } else { String::new() };
            Some(format!("{} destinataires : {named}{end}", all.len()))
        }
    }
}

/// Takes the place of the mail open: what is quoted is in the text.
pub fn pane(app: &App, writing: &Writing, cx: &mut Context) -> View {
    let field = |label: &str, value: &Signal<String>| {
        text_input(label, value.clone()).apply(bare_field).text_size(14.).flex_grow(1.).flex_basis(0.).min_w(0.)
    };
    let line = |label: &str, field: View| {
        row()
            .w_full()
            .h(LINE_HEIGHT)
            .shrink_0()
            .items_center()
            .border_edges(Insets { bottom: 1., ..Default::default() })
            .border_color(BORDER)
            .child(text(label.to_owned()).w(LABEL).shrink_0().text_size(13.).text_color(FAINT))
            .child(field)
    };
    let (mut to, subject) = (field("À", &writing.to), field("Objet", &writing.subject));
    let suggestions = Suggestions::new(app, &writing.to, cx);
    let sent_to = writing.to.clone();
    let mut body = text_area("Texte du mail", writing.body.clone())
        .apply(bare_field)
        .scrollbar_style(edge_bar())
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_h(0.)
        .pt(20.)
        .text_size(15.)
        .line_height(25.)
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
        .h(TOP)
        .mb(6.)
        .shrink_0()
        .items_center()
        .child(filling(text(writing.title).text_size(17.).font_weight(600).letter_spacing(-0.3)))
        .child(icon_button(
            icon(Icon::X, 16., MUTED),
            "Fermer",
            "Fermer et garder le brouillon (Échap)",
            with!([app] move || app.stop_writing()),
        ));
    let bottom = row()
        .w_full()
        .py(18.)
        .gap(10.)
        .shrink_0()
        .items_center()
        .child(primary(Some(Icon::Send), "Envoyer").on_click(with!([app] move || app.send())))
        .child(keys("Ctrl Entrée"))
        .child(filling(problem(&writing.problem)))
        .child(quiet(None, "Abandonner").on_click(with!([app] move || app.drop_writing())));
    let content = column()
        .w_full()
        .max_w(COLUMN)
        .h_full()
        .px(SIDE)
        .items_stretch()
        .on_mount(with!([app] move |node| *app.pane.borrow_mut() = Some(node)))
        .on_event(keys_down)
        .child(top)
        .when(app.several(), |view| view.child(line("De", sender(app, writing))))
        .child(line("À", suggestions.field(filling(editing(to)))))
        .child(switch_or_none(with!([sent_to] move || goes_to(&sent_to.get())), |told, _| {
            told.map(|told| muted(told, 13.).w_full().pl(LABEL).py(8.).shrink_0().text_wrap(true))
        }))
        .child(line("Objet", filling(editing(subject))))
        .child(editing(body).w_full().flex_grow(1.).flex_basis(0.).min_h(0.))
        .child(bottom)
        .relative()
        .child(
            suggestions
                .list()
                .absolute()
                .left(SIDE + LABEL - 10.)
                .top(TOP + 6. + LINE_HEIGHT * if app.several() { 2. } else { 1. } - 4.)
                .z(1),
        );
    entering(column().w_full().h_full().items_start().child(content), Duration::from_millis(160), 8.)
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
            let run = with!([from] move || {
                from.set(number);
            });
            Item::Entry {
                symbol: Box::new(symbol_of(line)),
                label: line.owner.address.clone(),
                keys: "",
                run: std::rc::Rc::new(run),
            }
        };
        under("Adresse d'envoi", open, anchor, app.lines.iter().map(choice).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_the_mail_goes_to_is_told() {
        for line in ["", "léa", "Lea@a.example", "lea@a.example, "] {
            assert_eq!(goes_to(line), None, "{line}");
        }
        assert_eq!(goes_to("Banque <x@b.example>").unwrap(), "Part à x@b.example");
        let hidden = format!("lea@a.example,{}x@b.example", " ".repeat(300));
        assert_eq!(goes_to(&hidden).unwrap(), "2 destinataires : lea@a.example, x@b.example");
        let many = (0..15).map(|at| format!("p{at}@a.example;")).collect::<String>();
        let told = goes_to(&many).unwrap();
        assert!(told.starts_with("15 destinataires : p0@") && told.ends_with("p11@a.example et 3 de plus"), "{told}");
    }
}
