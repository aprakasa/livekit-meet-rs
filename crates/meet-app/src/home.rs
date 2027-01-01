//! The first screen: start or join a meeting.

use gpui::{
    App, AppContext, Context, Div, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::Sizable;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};

use meet_core::MeetingLink;
use meet_ui::theme;

use crate::{appearance, server};

/// Where the user wants to go.
#[derive(Clone)]
pub enum Destination {
    /// A meeting on the configured server.
    Meeting(MeetingLink),
    /// Any LiveKit server, with a token made elsewhere.
    Custom {
        server_url: String,
        token: String,
        passphrase: Option<String>,
    },
}

pub enum HomeEvent {
    Open(Destination),
    /// Get tokens from the LiveKit Meet server at this address from now on.
    UseServer(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Meeting,
    Custom,
}

pub struct Home {
    tab: Tab,
    encrypted: bool,
    meet_server: String,
    /// Shown while the user changes it.
    is_changing_server: bool,
    new_server: Entity<InputState>,
    code: Entity<InputState>,
    server_url: Entity<InputState>,
    token: Entity<InputState>,
    passphrase: Entity<InputState>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<HomeEvent> for Home {}

impl Home {
    pub fn new(meet_server: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |placeholder: &'static str, masked: bool| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(masked)
            })
        };
        let new_server = input(server::short_name(server::DEFAULT), false);
        let code = input("Meeting code or link", false);
        let server_url = input("wss://my-project.livekit.cloud", false);
        let token = input("Token", true);
        let passphrase = input("Encryption passphrase (optional)", true);

        let subscriptions = [&new_server, &code, &server_url, &token, &passphrase]
            .map(|input| {
                cx.subscribe(input, |this, input, event, cx| match event {
                    InputEvent::PressEnter { .. } if input == this.new_server => {
                        this.use_server(cx);
                    }
                    InputEvent::PressEnter { .. } => this.join(cx),
                    InputEvent::Change => {
                        this.error = None;
                        cx.notify();
                    }
                    _ => {}
                })
            })
            .into();
        Self {
            tab: Tab::Meeting,
            encrypted: false,
            meet_server,
            is_changing_server: false,
            new_server,
            code,
            server_url,
            token,
            passphrase,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let link = MeetingLink::generate(self.encrypted);
        cx.emit(HomeEvent::Open(Destination::Meeting(link)));
    }

    fn join(&mut self, cx: &mut Context<Self>) {
        let destination = match self.tab {
            Tab::Meeting => MeetingLink::parse(&self.code.read(cx).value())
                .map(Destination::Meeting)
                .map_err(|err| err.to_string()),
            Tab::Custom => self.custom_destination(cx),
        };
        match destination {
            Ok(destination) => cx.emit(HomeEvent::Open(destination)),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    fn change_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = server::short_name(&self.meet_server).to_owned();
        self.new_server.update(cx, |input, cx| {
            input.set_value(current, window, cx);
            input.focus(window, cx);
        });
        self.is_changing_server = true;
        cx.notify();
    }

    fn use_server(&mut self, cx: &mut Context<Self>) {
        if let Some(server) = server::parse(&self.new_server.read(cx).value()) {
            server::remember(&server);
            self.meet_server.clone_from(&server);
            self.is_changing_server = false;
            self.error = None;
            cx.emit(HomeEvent::UseServer(server));
        } else {
            self.error = Some("enter an address such as meet.example.com".into());
        }
        cx.notify();
    }

    fn custom_destination(&self, cx: &Context<Self>) -> Result<Destination, String> {
        let value = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let server_url = value(&self.server_url);
        if !["ws://", "wss://", "http://", "https://"]
            .iter()
            .any(|scheme| server_url.starts_with(scheme))
        {
            return Err("enter the server's URL, starting with wss://".to_owned());
        }
        let token = value(&self.token);
        if token.is_empty() {
            return Err("enter a token".to_owned());
        }
        Ok(Destination::Custom {
            server_url,
            token,
            passphrase: Some(value(&self.passphrase)).filter(|value| !value.is_empty()),
        })
    }

    fn tab_button(&self, tab: Tab, label: &'static str, cx: &mut Context<Self>) -> Div {
        let button = Button::new(label)
            .w_full()
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                this.error = None;
                cx.notify();
            }));
        div().flex_1().child(if self.tab == tab {
            button
        } else {
            button.ghost()
        })
    }

    fn meeting_tab(&self, cx: &mut Context<Self>) -> Div {
        column()
            .child(
                Button::new("start")
                    .primary()
                    .large()
                    .w_full()
                    .label("Start a new meeting")
                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
            )
            .child(
                Checkbox::new("encrypted")
                    .label("Enable end-to-end encryption")
                    .checked(self.encrypted)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.encrypted = *checked;
                        cx.notify();
                    })),
            )
            .child(div().h(px(1.)).w_full().bg(theme::border(cx)))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().child(Input::new(&self.code)))
                    .child(
                        Button::new("join")
                            .label("Join")
                            .on_click(cx.listener(|this, _, _, cx| this.join(cx))),
                    ),
            )
            .child(self.server_row(cx))
    }

    /// Which LiveKit Meet the meetings are on, and the way to change it.
    fn server_row(&self, cx: &mut Context<Self>) -> Div {
        let row = div().flex().items_center().gap(px(8.));
        if self.is_changing_server {
            return row
                .child(div().flex_1().child(Input::new(&self.new_server)))
                .child(
                    Button::new("use-server")
                        .label("Save")
                        .on_click(cx.listener(|this, _, _, cx| this.use_server(cx))),
                );
        }
        row.text_size(px(14.))
            .text_color(theme::muted_text(cx))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(format!("Server: {}", server::short_name(&self.meet_server))),
            )
            .child(
                Button::new("change-server")
                    .ghost()
                    .small()
                    .label("Change")
                    .on_click(cx.listener(|this, _, window, cx| this.change_server(window, cx))),
            )
    }

    fn custom_tab(&self, cx: &mut Context<Self>) -> Div {
        column()
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(theme::muted_text(cx))
                    .child("Connect to any LiveKit Cloud project or self-hosted server."),
            )
            .child(Input::new(&self.server_url))
            .child(Input::new(&self.token).mask_toggle())
            .child(Input::new(&self.passphrase).mask_toggle())
            .child(
                Button::new("connect")
                    .primary()
                    .large()
                    .w_full()
                    .label("Connect")
                    .on_click(cx.listener(|this, _, _, cx| this.join(cx))),
            )
    }
}

pub fn column() -> Div {
    div().flex().flex_col().gap(px(14.))
}

/// The panel in the middle of the window that the first screens share.
pub fn card(cx: &App) -> Div {
    column()
        .w(px(440.))
        .p(px(24.))
        .rounded(px(10.))
        .border_1()
        .border_color(theme::border(cx))
        .bg(theme::surface(cx))
}

/// The appearance menu, out of the card's way.
pub fn corner_menu(cx: &App) -> Div {
    div()
        .absolute()
        .top(px(12.))
        .right(px(12.))
        .child(appearance::menu(cx))
}

pub fn error_text(error: &SharedString, cx: &App) -> Div {
    div()
        .text_size(px(14.))
        .text_color(theme::danger(cx))
        .child(error.clone())
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = div()
            .flex()
            .gap(px(4.))
            .child(self.tab_button(Tab::Meeting, "Meeting", cx))
            .child(self.tab_button(Tab::Custom, "Custom server", cx));
        let content = match self.tab {
            Tab::Meeting => self.meeting_tab(cx),
            Tab::Custom => self.custom_tab(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(24.))
            .relative()
            .child(corner_menu(cx))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .text_size(px(34.))
                    .child("LiveKit")
                    .child(div().text_color(theme::brand(cx)).child("Meet")),
            )
            .child(
                card(cx)
                    .child(tabs)
                    .child(content)
                    .when_some(self.error.as_ref(), |this, error| {
                        this.child(error_text(error, cx))
                    }),
            )
    }
}
