//! Switches between the screens.

use gpui::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div,
};
use gpui_component::WindowExt;
use gpui_component::notification::Notification;

use meet_core::MeetingLink;
use meet_ui::theme;

use crate::api::Services;
use crate::home::{Destination, Home, HomeEvent};
use crate::pre_join::{PreJoin, PreJoinEvent, Ticket};
use crate::room::{RoomClosed, RoomView};

struct Screen {
    view: AnyView,
    _events: Subscription,
}

/// The window's content: one screen at a time.
pub struct MeetApp {
    services: Services,
    screen: Screen,
}

impl MeetApp {
    pub fn new(services: Services, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let screen = Self::home(&services, window, cx);
        Self { services, screen }
    }

    fn home(services: &Services, window: &mut Window, cx: &mut Context<Self>) -> Screen {
        let home = cx.new(|cx| Home::new(services.api_url.clone(), window, cx));
        let events = cx.subscribe_in(&home, window, |this, _, event, window, cx| match event {
            HomeEvent::Open(destination) => this.show_pre_join(destination.clone(), window, cx),
            HomeEvent::UseServer(server) => this.services.api_url.clone_from(server),
        });
        Screen {
            view: home.into(),
            _events: events,
        }
    }

    fn show(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.screen = screen;
        cx.notify();
    }

    fn show_pre_join(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A link may lead to another server, but only for its own meeting.
        let services = match &destination {
            Destination::Meeting(MeetingLink {
                server: Some(server),
                ..
            }) => self.services.on_server(server),
            _ => self.services.clone(),
        };
        let for_room = services.clone();
        let view = cx.new(|cx| PreJoin::new(services, destination, window, cx));
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, _, event, window, cx| match event {
                PreJoinEvent::Back => {
                    let home = Self::home(&this.services, window, cx);
                    this.show(home, cx);
                }
                PreJoinEvent::Join(ticket) => {
                    this.show_room(for_room.clone(), (**ticket).clone(), window, cx);
                }
            },
        );
        let screen = Screen {
            view: view.into(),
            _events: events,
        };
        self.show(screen, cx);
    }

    fn show_room(
        &mut self,
        services: Services,
        ticket: Ticket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.new(|cx| RoomView::new(services, ticket, window, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
            let RoomClosed { error } = event;
            window.close_all_dialogs(cx);
            if let Some(error) = error {
                let note = Notification::error(error.clone()).autohide(false);
                window.push_notification(note, cx);
            }
            let home = Self::home(&this.services, window, cx);
            this.show(home, cx);
        });
        let screen = Screen {
            view: view.into(),
            _events: events,
        };
        self.show(screen, cx);
    }
}
impl Render for MeetApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(theme::background(cx))
            .text_color(theme::text(cx))
            .child(self.screen.view.clone())
    }
}
