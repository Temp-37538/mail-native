//! The mail being written.
use super::{reader::SIDE, sidebar::symbol_of, suggest::Suggestions};
use crate::{
    app::{App, Writing},
    files,
    menu::{Item, editing, under},
    motion::entering,
    pen::Pen,
    ui::*,
    with,
};
use mail_data::{
    Joined,
    text::{address_of, people},
};
use std::{cell::Cell, rc::Rc, time::Duration};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, Key},
    platform::{FilePicker, PlatformService},
    reactive::Signal,
    scene::Insets,
    semantics::Live,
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

/// What to say of an answer that does not go to who wrote the mail: they ask
/// for that, as a shop does, or someone who wants what was meant for another.
fn diverted(line: &str, sender: &str) -> Option<String> {
    let all: Vec<String> = people(line).filter_map(address_of).collect();
    if all.is_empty() || all.contains(&sender.to_lowercase()) {
        return None;
    }
    let sender = if sender.is_empty() { String::new() } else { format!(", {sender}") };
    let named = all.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    Some(format!("Ta réponse ira à {named}, pas à l'expéditeur du mail{sender}. Vérifie l'adresse avant d'envoyer."))
}

/// Says it under the « À » field as long as it is so, with the way to answer
/// the sender all the same.
fn diverted_line(writing: &Writing) -> View {
    let Some(sender) = writing.instead_of().map(str::to_owned) else { return column() };
    let to = writing.to.clone();
    let told = with!([to, sender] move || diverted(&to.get(), &sender));
    switch_or_none(told, move |told, _| {
        told.map(|told| {
            let back = with!([to, sender] move || {
                to.set(sender.clone());
            });
            row()
                .w_full()
                .pl(LABEL)
                .py(8.)
                .gap(10.)
                .shrink_0()
                .items_center()
                .border_edges(Insets { bottom: 1., ..Default::default() })
                .border_color(BORDER)
                .child(icon(Icon::Alert, 16., DANGER))
                .child(filling(text(told).text_size(13.).line_height(19.).text_wrap(true).live(Live::Polite)))
                .when(!sender.is_empty(), |view| {
                    view.child(quiet(None, "Répondre à l'expéditeur").mr(-14.).on_click(back))
                })
        })
    })
    .w_full()
    .shrink_0()
}

/// A line of the form.
fn line(label: &str, field: View) -> View {
    row()
        .w_full()
        .h(LINE_HEIGHT)
        .shrink_0()
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(BORDER)
        .child(text(label.to_owned()).w(LABEL).shrink_0().text_size(13.).text_color(FAINT))
        .child(field)
}

fn field(label: &str, value: &Signal<String>) -> View {
    text_input(label, value.clone()).apply(bare_field).text_size(14.).flex_grow(1.).flex_basis(0.).min_w(0.)
}

/// A line of people: what is typed, who may be meant, and to whom it goes. What
/// is offered lies over the lines that follow.
fn people_line(
    app: &App,
    label: &str,
    who: &Signal<String>,
    takes_keys: bool,
    end: Option<View>,
    cx: &mut Context,
) -> View {
    let suggestions = Suggestions::new(app, who, cx);
    let input = if takes_keys { focused(field(label, who), 0, cx) } else { field(label, who) };
    let told = switch_or_none(with!([who] move || goes_to(&who.get())), |told, _| {
        told.map(|told| muted(told, 13.).w_full().pl(LABEL).py(8.).shrink_0().text_wrap(true))
    });
    let content = row().w_full().gap(12.).items_center().child(suggestions.field(filling(editing(input))));
    column()
        .w_full()
        .shrink_0()
        .items_stretch()
        .relative()
        .child(line(label, filling(content.when_some(end, |view, end| view.child(end)))))
        .child(told)
        .child(suggestions.list().absolute().left(LABEL - 10.).top(LINE_HEIGHT - 4.))
}

/// The files that go with the mail, each with the way to take it off.
fn joined(app: &App, writing: &Writing, cx: &mut Context) -> View {
    let one = with!([app] move |file: &Joined| {
        let name = files::parted(&file.name);
        row()
            .h(30.)
            .pl(10.)
            .pr(2.)
            .gap(8.)
            .items_center()
            .rounded(8.)
            .border_1()
            .border_color(BORDER)
            .child(
                row()
                    .child(text(name.0.to_owned()).text_size(13.).truncate().max_w(260.))
                    .child(text(name.1.to_owned()).text_size(13.).shrink_0()),
            )
            .child(text(weight(file.bytes)).text_size(12.).text_color(FAINT).shrink_0())
            .child(square_button(
                icon(Icon::X, 13., FAINT),
                26.,
                &format!("Retirer {}", file.name),
                "Retirer",
                with!([app, file] move || app.unjoin(&file)),
            ))
    });
    let (files, joining) = (writing.files.clone(), writing.joining.clone());
    let files = switch_or_none(
        with!([files, joining] move || (files.get(), joining.get() > 0)),
        move |(files, is_joining), _| {
            (is_joining || !files.is_empty()).then(|| {
                row()
                    .w_full()
                    .pt(14.)
                    .gap(8.)
                    .flex_wrap()
                    .items_center()
                    .children(files.iter().map(&one).collect::<Vec<_>>())
                    .when(is_joining, |view| view.child(muted("Ajout en cours…", 13.)))
            })
        },
    )
    .w_full();
    // Many of them leave the text its room.
    scroll(cx.state(0.)).scrollbar_style(edge_bar()).w_full().max_h(130.).shrink_0().child(files)
}

/// Has the person choose files to go with the mail.
fn join_button(app: &App, cx: &mut Context) -> View {
    let (platform, tasks) = (cx.try_service::<PlatformService>(), cx.tasks());
    let choose = with!([app] move || {
        let Some(platform) = platform.clone() else { return };
        let picker = FilePicker { title: "Joindre des fichiers".into(), multiple: true, ..Default::default() };
        let app = app.clone();
        tasks.spawn(async move {
            if let Ok(chosen) = platform.0.open_files(picker).await {
                app.join(chosen);
            }
        });
    });
    quiet(Some(Icon::Clip), "Joindre").on_click(choose).tooltip("Joindre des fichiers, ou les glisser ici")
}

/// Takes the place of the mail open: what is quoted is in the text.
pub fn pane(app: &App, writing: &Rc<Writing>, cx: &mut Context) -> View {
    // The lines of those in copy show once asked for, or when there are some.
    let copied = [&writing.cc, &writing.bcc].iter().any(|line| !line.with_untracked(String::is_empty));
    let (copies, asked) = (cx.state(copied), Cell::new(false));
    let add = switch_or_none(with!([copies] move || copies.get()), {
        let copies = copies.clone();
        move |shown, _| {
            let show = with!([copies] move || {
                copies.set(true);
            });
            (!shown).then(|| {
                quiet(None, "Cc Cci")
                    .h(28.)
                    .px(10.)
                    .mr(-10.)
                    .text_color(MUTED)
                    // Tab goes on to the next field.
                    .focusable(false)
                    .on_click(show)
                    .tooltip("Ajouter une copie")
            })
        }
    });
    let to = people_line(app, "À", &writing.to, !writing.is_addressed(), Some(add), cx).z(3);
    let copies = switch_or_none(with!([copies] move || copies.get()), {
        let (app, cc, bcc) = (app.clone(), writing.cc.clone(), writing.bcc.clone());
        move |shown, cx| {
            // Asked for just now, it is to be typed in.
            let takes_keys = asked.replace(true) || !copied;
            shown.then(|| {
                column()
                    .w_full()
                    .items_stretch()
                    .child(people_line(&app, "Cc", &cc, takes_keys, None, cx).z(1))
                    .child(people_line(&app, "Cci", &bcc, false, None, cx))
            })
        }
    });
    let pen = Pen::new(&writing.body, &writing.bold, cx);
    let sign = with!([app, pen, writing] move || {
        let from = writing.from.get();
        // Set while the mail is open, in the settings above it.
        app.preferences.signatures_changed.get();
        app.runtime.untracked(|| writing.sign_again(&pen, from, app.signature(from)));
    });
    cx.retain(app.runtime.effect(sign));
    let mut body = pen
        .area("Texte du mail")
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
    if writing.is_addressed() {
        body = focused(body, writing.caret(), cx);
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
        // A small window has no room for all of it on one line.
        .flex_wrap()
        .shrink_0()
        .items_center()
        .child(primary(Some(Icon::Send), "Envoyer").on_click(with!([app] move || app.send())))
        .child(keys("Ctrl Entrée"))
        .child(join_button(app, cx))
        .child(pen.buttons())
        .child(filling(row()))
        .child(quiet(None, "Abandonner").on_click(with!([app] move || app.drop_writing())));
    let content = column()
        .w_full()
        .h_full()
        .px(SIDE)
        .items_stretch()
        .on_mount(with!([app] move |node| *app.pane.borrow_mut() = Some(node)))
        .on_event(keys_down)
        .on_files_drop(with!([app] move |dropped, _| app.join(dropped.to_vec())))
        .child(top)
        .when(app.several(), |view| view.child(line("De", sender(app, writing))))
        .child(to)
        .child(diverted_line(writing))
        .child(copies.flex_col().items_stretch().w_full().shrink_0().z(2))
        .child(line("Objet", filling(editing(field("Objet", &writing.subject)))))
        .child(editing(body).w_full().flex_grow(1.).flex_basis(0.).min_h(0.))
        .child(joined(app, writing, cx))
        .child(problem(&writing.problem).w_full().shrink_0())
        .child(bottom);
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
    fn an_answer_that_goes_elsewhere_is_told() {
        let sender = "Lea@a.example";
        let told = diverted("aide@b.example", sender).unwrap();
        assert!(told.contains("ira à aide@b.example, pas à l'expéditeur du mail, Lea@a.example."), "{told}");
        for line in ["", "aide", "lea@a.example", "aide@b.example, Léa <lea@a.example>"] {
            assert_eq!(diverted(line, sender), None, "{line}");
        }
        assert!(diverted("aide@b.example", "").is_some());
    }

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
