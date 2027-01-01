//! Asks which site to search with. Shown after the first selection, while no engine is set.
use crate::engine::{BUILT_IN, Encoding, Engine, Form};
use crate::theme::Theme;
use gtk4::prelude::*;
use gtk4::{Align, Orientation, cairo, gdk, glib};
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

/// Matches the `chooser-close` animation in the style sheet.
const CLOSE_TIME: Duration = Duration::from_millis(150);
const CARD_WIDTH: i32 = 460;
/// Room for the shadow and for the opening animation.
const CARD_MARGIN: i32 = 24;
/// In characters. Narrower than the card, so that its width stays the same on both pages.
const TEXT_WIDTH: i32 = 44;
const MAX_LIST_HEIGHT: i32 = 560;

const LIST_PAGE: &str = "list";
const FORM_PAGE: &str = "form";

const FORM_HELP: &str = "On the site, right-click the button for uploading a picture and choose Inspect. \
    The link is the “action” of the surrounding <form>, and the field is the “name” of the <input type=\"file\">.";

/// The user's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The name in the configuration.
    pub id: String,
    pub engine: Engine,
    /// The engine was entered by the user and isn't in the configuration yet.
    pub is_new: bool,
}

type Answer = Box<dyn FnOnce(Option<Choice>)>;

struct Inner {
    window: gtk4::Window,
    style: gtk4::CssProvider,
    pages: gtk4::Stack,
    list: gtk4::ListBox,
    /// The engines in the order of the list. The row after them is for a new one.
    choices: Vec<Choice>,
    link: gtk4::Entry,
    field: gtk4::Entry,
    is_base64: gtk4::CheckButton,
    problem: gtk4::Label,
    answer: RefCell<Option<Answer>>,
}

pub struct Chooser(Rc<Inner>);

fn describe(id: &str) -> &'static str {
    match id {
        "google" => "Google Lens. May ask whether you are a robot",
        "bing" => "Microsoft's picture search",
        "yandex" => "The Russian search site",
        "saucenao" => "For anime and art",
        "tineye" => "Finds copies of the same picture",
        _ => "From your settings",
    }
}

/// The user's own engines replace built-in ones with the same name, as in the configuration.
fn choices(own: &BTreeMap<String, Form>) -> Vec<Choice> {
    let built_in = BUILT_IN.into_iter().filter(|id| !own.contains_key(*id));
    let built_in = built_in.filter_map(|id| Some((id.to_string(), Engine::built_in(id)?)));
    let own = own.iter().map(|(id, form)| (id.clone(), Engine::own(id, form.clone())));
    built_in.chain(own).map(|(id, engine)| Choice { id, engine, is_new: false }).collect()
}

/// Checks what the user entered. The error is a sentence for the user.
fn new_choice(link: &str, field: &str, encoding: Encoding, taken: &[Choice]) -> Result<Choice, String> {
    let (link, field) = (link.trim(), field.trim());
    if link.is_empty() {
        return Err("Enter the link that the site's upload form sends pictures to.".into());
    }
    let address = if link.contains("://") { link.to_string() } else { format!("https://{link}") };
    let form = Form { address, field: field.into(), encoding };
    let host = form.host().ok_or("This link can't be used. It should look like https://example.com/search")?;
    if field.is_empty() {
        return Err("Enter the name of the upload field, for example image or file.".into());
    }
    let name = host.trim_start_matches("www.");
    let is_taken = |id: &str| taken.iter().any(|choice| choice.id == id);
    let mut id = name.to_string();
    let mut number = 2;
    while is_taken(&id) {
        id = format!("{name}-{number}");
        number += 1;
    }
    Ok(Choice { engine: Engine::own(&id, form), id, is_new: true })
}

fn style_sheet(theme: &Theme) -> String {
    let Theme { border: accent, card, selected, text, muted, on_accent, error, .. } = theme;
    format!(
        "window.snoop-chooser {{ background: none; color: {text}; }}
        .snoop-chooser .card {{
            background: {card}; border-radius: 25px; padding: 22px 14px 14px 14px; margin: {CARD_MARGIN}px;
            box-shadow: 0 4px 20px alpha(black, 0.45);
            animation: chooser-open 400ms cubic-bezier(0.38, 1.21, 0.22, 1.00);
        }}
        .snoop-chooser.closing .card {{ animation: chooser-close 150ms ease-out forwards; }}
        .snoop-chooser .title {{ font-size: 18px; font-weight: 600; }}
        .snoop-chooser .muted {{ color: {muted}; font-size: 13px; }}
        .snoop-chooser .problem {{ color: {error}; font-size: 13px; }}
        .snoop-chooser .engine {{ font-size: 15px; }}
        .snoop-chooser list, .snoop-chooser scrolledwindow {{ background: none; }}
        .snoop-chooser row {{
            background: none; color: {text}; border-radius: 15px; padding: 9px 12px; outline: none;
            transition: background 150ms;
        }}
        .snoop-chooser row:hover, .snoop-chooser row:selected, .snoop-chooser row:focus-visible {{
            background: {selected};
        }}
        .snoop-chooser entry {{
            background: {selected}; color: {text}; caret-color: {accent}; border: none; box-shadow: none;
            outline: 2px solid transparent; outline-offset: -2px; border-radius: 15px; padding: 6px 14px;
            min-height: 30px; transition: outline-color 150ms;
        }}
        .snoop-chooser entry:focus-within {{ outline-color: {accent}; }}
        .snoop-chooser entry placeholder {{ color: {muted}; }}
        .snoop-chooser checkbutton {{ color: {text}; }}
        .snoop-chooser check:checked {{ background: {accent}; color: {on_accent}; border-color: {accent}; }}
        .snoop-chooser button {{
            background: {selected}; color: {text}; border: none; box-shadow: none; border-radius: 99px;
            padding: 6px 18px; transition: opacity 150ms;
        }}
        .snoop-chooser button.main {{ background: {accent}; color: {on_accent}; }}
        .snoop-chooser button:hover {{ opacity: 0.85; }}
        .snoop-chooser button:focus-visible {{ outline: 2px solid {accent}; outline-offset: 2px; }}
        @keyframes chooser-open {{ from {{ opacity: 0; transform: translateY(16px) scale(0.96); }} }}
        @keyframes chooser-close {{ to {{ opacity: 0; }} }}"
    )
}

fn label(text: &str, class: &str) -> gtk4::Label {
    // Without a limit, long texts make the card wider instead of wrapping.
    gtk4::Label::builder().label(text).css_classes([class]).xalign(0.0).wrap(true).max_width_chars(TEXT_WIDTH).build()
}

fn row(title: &str, description: &str) -> gtk4::ListBoxRow {
    let content = gtk4::Box::new(Orientation::Vertical, 1);
    content.append(&label(title, "engine"));
    content.append(&label(description, "muted"));
    gtk4::ListBoxRow::builder().child(&content).build()
}

fn page(title: &str, description: &str) -> gtk4::Box {
    let page = gtk4::Box::new(Orientation::Vertical, 12);
    let heading = gtk4::Box::builder().orientation(Orientation::Vertical).spacing(4).build();
    heading.set_margin_start(12);
    heading.set_margin_end(12);
    heading.append(&label(title, "title"));
    heading.append(&label(description, "muted"));
    page.append(&heading);
    page
}

impl Chooser {
    /// Shows the list on a monitor. `answer` is called once, with `None` if the user cancels.
    pub fn open(
        monitor: &gdk::Monitor,
        theme: &Theme,
        own: &BTreeMap<String, Form>,
        answer: impl FnOnce(Option<Choice>) + 'static,
    ) -> Self {
        let style = gtk4::CssProvider::new();
        style.load_from_string(&style_sheet(theme));
        gtk4::style_context_add_provider_for_display(
            &monitor.display(),
            &style,
            gtk4::STYLE_PROVIDER_PRIORITY_USER + 1,
        );
        // Without a width, GTK makes the window so wide that no text has to wrap.
        let width = CARD_WIDTH + 2 * CARD_MARGIN;
        let window =
            gtk4::Window::builder().default_width(width).decorated(false).css_classes(["snoop-chooser"]).build();
        window.init_layer_shell();
        window.set_namespace(Some("snoop-chooser"));
        window.set_layer(Layer::Overlay);
        window.set_monitor(Some(monitor));

        let problem = label("", "problem");
        problem.set_visible(false);
        let chooser = Self(Rc::new(Inner {
            window,
            style,
            pages: gtk4::Stack::builder()
                .transition_type(gtk4::StackTransitionType::SlideLeftRight)
                .transition_duration(250)
                .build(),
            list: gtk4::ListBox::new(),
            choices: choices(own),
            link: gtk4::Entry::builder().placeholder_text("https://example.com/search").build(),
            field: gtk4::Entry::builder().placeholder_text("image").build(),
            is_base64: gtk4::CheckButton::with_label("Send the picture as Base64 text (rarely needed)"),
            problem,
            answer: RefCell::new(Some(Box::new(answer))),
        }));
        chooser.build();
        chooser.0.window.present();
        chooser.0.show_list();
        chooser
    }

    pub fn cancel(&self) {
        self.0.finish(None);
    }

    fn build(&self) {
        let inner = &self.0;
        inner.pages.add_named(&self.list_page(), Some(LIST_PAGE));
        inner.pages.add_named(&self.form_page(), Some(FORM_PAGE));
        let card = gtk4::Box::builder().css_classes(["card"]).halign(Align::Center).valign(Align::Center).build();
        card.set_size_request(CARD_WIDTH, -1);
        inner.pages.set_hexpand(true);
        card.append(&inner.pages);

        inner.window.set_child(Some(&card));

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            inner,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                if inner.pages.visible_child_name().as_deref() == Some(FORM_PAGE) {
                    inner.show_list();
                } else {
                    inner.finish(None);
                }
                glib::Propagation::Stop
            }
        ));
        inner.window.add_controller(keys);
    }

    fn list_page(&self) -> gtk4::Box {
        let inner = &self.0;
        let page = page("Where should Snoop search?", "You can change this later in config.toml.");
        for choice in &inner.choices {
            inner.list.append(&row(&choice.engine.name, describe(&choice.id)));
        }
        inner.list.append(&row("Other…", "Enter the link of another site"));
        inner.list.connect_row_activated(glib::clone!(
            #[weak]
            inner,
            move |_, row| match inner.choices.get(row.index() as usize) {
                Some(choice) => inner.finish(Some(choice.clone())),
                None => inner.show_form(),
            }
        ));
        let scroller = gtk4::ScrolledWindow::builder()
            .child(&inner.list)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_LIST_HEIGHT)
            .build();
        page.append(&scroller);
        page
    }

    fn form_page(&self) -> gtk4::Box {
        let inner = &self.0;
        let page = page("Another site", FORM_HELP);
        let inputs = gtk4::Box::builder().orientation(Orientation::Vertical).spacing(8).build();
        inputs.set_margin_start(12);
        inputs.set_margin_end(12);
        inputs.set_margin_bottom(8);
        for (title, entry) in [("Link", &inner.link), ("Name of the upload field", &inner.field)] {
            inputs.append(&label(title, "engine"));
            inputs.append(entry);
            entry.connect_changed(glib::clone!(
                #[weak]
                inner,
                move |_| inner.problem.set_visible(false)
            ));
            entry.connect_activate(glib::clone!(
                #[weak]
                inner,
                move |_| inner.submit()
            ));
        }
        inputs.append(&inner.is_base64);
        inputs.append(&inner.problem);

        let back = gtk4::Button::with_label("Back");
        back.connect_clicked(glib::clone!(
            #[weak]
            inner,
            move |_| inner.show_list()
        ));
        let search = gtk4::Button::builder().label("Save and search").css_classes(["main"]).build();
        search.connect_clicked(glib::clone!(
            #[weak]
            inner,
            move |_| inner.submit()
        ));
        let buttons =
            gtk4::Box::builder().spacing(8).halign(Align::End).valign(Align::End).vexpand(true).margin_top(6).build();
        buttons.append(&back);
        buttons.append(&search);
        inputs.append(&buttons);
        page.append(&inputs);
        page
    }
}

impl Inner {
    fn show_list(&self) {
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        self.pages.set_visible_child_name(LIST_PAGE);
        if let Some(row) = self.list.selected_row().or_else(|| self.list.row_at_index(0)) {
            row.grab_focus();
        }
    }

    fn show_form(&self) {
        // The user may have to look up the values in the browser.
        self.window.set_keyboard_mode(KeyboardMode::OnDemand);
        self.pages.set_visible_child_name(FORM_PAGE);
        self.link.grab_focus();
    }

    fn submit(self: &Rc<Self>) {
        let encoding = if self.is_base64.is_active() { Encoding::Base64 } else { Encoding::File };
        match new_choice(&self.link.text(), &self.field.text(), encoding, &self.choices) {
            Ok(choice) => self.finish(Some(choice)),
            Err(why) => {
                self.problem.set_label(&why);
                self.problem.set_visible(true);
            }
        }
    }

    /// Gives the answer and fades out. The desktop can be used again at once.
    fn finish(&self, choice: Option<Choice>) {
        let Some(answer) = self.answer.take() else { return };
        self.window.set_keyboard_mode(KeyboardMode::None);
        if let Some(surface) = self.window.surface() {
            surface.set_input_region(Some(&cairo::Region::create()));
        }
        self.window.add_css_class("closing");
        let (window, style) = (self.window.clone(), self.style.clone());
        glib::timeout_add_local_once(CLOSE_TIME, move || {
            gtk4::style_context_remove_provider_for_display(&gtk4::prelude::WidgetExt::display(&window), &style);
            window.destroy();
        });
        answer(choice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Upload;

    fn form(address: &str) -> Form {
        Form { address: address.into(), field: "image".into(), encoding: Encoding::File }
    }

    #[test]
    fn own_engines_are_listed_after_the_built_in_ones() {
        let own =
            BTreeMap::from([("mine".into(), form("https://a.example")), ("bing".into(), form("https://b.example"))]);
        let choices = choices(&own);
        let ids: Vec<&str> = choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["google", "yandex", "saucenao", "tineye", "bing", "mine"]);
    }

    #[test]
    fn a_new_engine_is_named_after_its_site() {
        let choice = new_choice(" www.example.com/up ", " image ", Encoding::File, &[]).unwrap();
        assert_eq!(choice.id, "example.com");
        assert_eq!(choice.engine.upload, Upload::Form(form("https://www.example.com/up")));
        let second = new_choice("https://example.com", "image", Encoding::File, &[choice]).unwrap();
        assert_eq!(second.id, "example.com-2");
    }

    #[test]
    fn mistakes_are_explained() {
        for (link, field, expected) in [
            ("", "image", "Enter the link"),
            ("file:///etc", "image", "can't be used"),
            ("https://", "image", "can't be used"),
            ("not a link", "image", "can't be used"),
            ("https://example.com", " ", "name of the upload field"),
        ] {
            let message = new_choice(link, field, Encoding::File, &[]).unwrap_err();
            assert!(message.contains(expected), "{message}");
        }
    }
}
