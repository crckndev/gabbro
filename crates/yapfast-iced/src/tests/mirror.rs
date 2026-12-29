//! The window run without a window: signed in to the fake Discord as the
//! person would be, it takes the steps a script sends over a local socket
//! (moves, clicks, keys, pictures), so Discord's own interface can be led
//! through the same steps beside it and the two compared pixel by pixel.
//! `YAPFAST_MIRROR` names the port it listens on; not run with the rest.

use std::{
    io::{BufRead as _, BufReader, Write as _},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use iced::{Event, Point, Size, advanced::renderer::Headless as _, keyboard, mouse, window};
use iced_runtime::{
    Action, UserInterface,
    core::{clipboard, widget},
    futures::{
        Executor as _, Runtime,
        futures::{StreamExt as _, channel::mpsc as channel},
        subscription,
    },
    task, user_interface,
};
use serde_json::{Value, json};
use yapfast_core::runtime::BackgroundRuntime;

use crate::{
    app::{App, Message},
    client::Client,
    desktop::Heard,
};

struct Clipboard(Option<String>);

impl clipboard::Clipboard for Clipboard {
    fn read(&self, _: clipboard::Kind) -> Option<String> {
        self.0.clone()
    }
    fn write(&mut self, _: clipboard::Kind, contents: String) {
        self.0 = Some(contents);
    }
}

type Out = Action<Message>;

struct Mirror {
    app: App,
    runtime: Runtime<crate::Exec, channel::Sender<Out>, Out>,
    out: channel::Receiver<Out>,
    renderer: iced::Renderer,
    cache: Option<user_interface::Cache>,
    size: Size,
    scale: f32,
    cursor: mouse::Cursor,
    clipboard: Clipboard,
    id: window::Id,
}

impl Mirror {
    fn run(&mut self, task: iced::Task<Message>) {
        if let Some(stream) = task::into_stream(task) {
            self.runtime.run(stream.boxed());
        }
    }

    fn update(&mut self, message: Message) {
        let task = self.runtime.enter(|| self.app.update(message));
        self.run(task);
        self.track();
    }

    fn track(&mut self) {
        let wanted = self.runtime.enter(|| self.app.subscription().map(Action::Output));
        self.runtime.track(subscription::into_recipes(wanted));
    }

    /// What the runtime has for the window now.
    fn drain(&mut self) {
        while let Ok(action) = self.out.try_recv() {
            match action {
                Action::Output(message) => self.update(message),
                Action::Widget(operation) => self.operate(operation),
                Action::Window(action) => self.window_action(action),
                _ => {}
            }
        }
    }

    fn operate(&mut self, operation: Box<dyn widget::Operation>) {
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let mut next = Some(operation);
        while let Some(mut current) = next.take() {
            ui.operate(&self.renderer, current.as_mut());
            if let widget::operation::Outcome::Chain(more) = current.finish() {
                next = Some(more);
            }
        }
        self.cache = Some(ui.into_cache());
    }

    fn window_action(&mut self, action: iced_runtime::window::Action) {
        use iced_runtime::window::Action as Ask;
        match action {
            Ask::GetOldest(sender) | Ask::GetLatest(sender) => {
                let _ = sender.send(Some(self.id));
            }
            Ask::GetSize(_, sender) => {
                let _ = sender.send(self.size);
            }
            Ask::GetMaximized(_, sender) => {
                let _ = sender.send(false);
            }
            Ask::GetMinimized(_, sender) => {
                let _ = sender.send(Some(false));
            }
            Ask::GetScaleFactor(_, sender) => {
                let _ = sender.send(self.scale);
            }
            Ask::GetMode(_, sender) => {
                let _ = sender.send(window::Mode::Windowed);
            }
            _ => {}
        }
    }

    /// Hands `events` to the widgets, then what came out to the app.
    fn send(&mut self, events: &[Event]) {
        for event in events {
            match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    self.cursor = mouse::Cursor::Available(*position);
                }
                Event::Mouse(mouse::Event::CursorLeft) => self.cursor = mouse::Cursor::Unavailable,
                _ => {}
            }
        }
        let mut messages = Vec::new();
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let (_, statuses) = ui.update(
            events,
            self.cursor,
            &mut self.renderer,
            &mut self.clipboard,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        for (event, status) in events.iter().zip(statuses) {
            self.runtime.broadcast(subscription::Event::Interaction {
                window: self.id,
                event: event.clone(),
                status,
            });
        }
        for message in messages {
            self.update(message);
        }
    }

    fn redraw(&mut self) {
        self.send(&[Event::Window(window::Event::RedrawRequested(Instant::now()))]);
    }

    /// Goes on as the window would for `long`: tasks, timers and frames.
    fn settle(&mut self, long: Duration) {
        let until = Instant::now() + long;
        loop {
            self.drain();
            self.redraw();
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn picture(&mut self, path: &str) {
        self.redraw();
        let theme = self.app.theme();
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let _ = ui.update(
            &[Event::Window(window::Event::RedrawRequested(Instant::now()))],
            self.cursor,
            &mut self.renderer,
            &mut self.clipboard,
            &mut Vec::new(),
        );
        let style = self.app.window_style(&theme);
        ui.draw(
            &mut self.renderer,
            &theme,
            &iced::advanced::renderer::Style { text_color: style.text_color },
            self.cursor,
        );
        self.cache = Some(ui.into_cache());
        let pixels = Size::new(
            (self.size.width * self.scale).round() as u32,
            (self.size.height * self.scale).round() as u32,
        );
        let rgba = self.renderer.screenshot(pixels, self.scale, style.background_color);
        let mut file = std::fs::File::create(path).expect("a picture file");
        writeln!(file, "{} {}", pixels.width, pixels.height).expect("written");
        file.write_all(&rgba).expect("written");
    }

    /// Every text in view with where it is.
    fn texts(&mut self) -> Value {
        use iced_test::selector::Candidate;
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(self.app.view(), self.size, cache, &mut self.renderer);
        let mut found = Vec::new();
        {
            let mut look = iced_test::Selector::find(|candidate: Candidate<'_>| {
                if let Candidate::Text { content, bounds, visible_bounds, .. } = candidate
                    && visible_bounds.is_some()
                {
                    found.push(json!([content, bounds.x, bounds.y, bounds.width, bounds.height]));
                }
                None::<()>
            });
            ui.operate(&self.renderer, &mut widget::operation::black_box(&mut look));
        }
        self.cache = Some(ui.into_cache());
        Value::Array(found)
    }

    fn at(value: &Value) -> Point {
        Point::new(value[0].as_f64().unwrap_or(0.0) as f32, value[1].as_f64().unwrap_or(0.0) as f32)
    }

    fn step(&mut self, step: &Value) -> Value {
        if let Some(size) = step["size"].as_array() {
            self.size = Size::new(size[0].as_f64().unwrap_or(1440.0) as f32, size[1].as_f64().unwrap_or(900.0) as f32);
            self.scale = size.get(2).and_then(Value::as_f64).unwrap_or(1.0) as f32;
            self.app.shell.frame = self.size;
            self.send(&[Event::Window(window::Event::Resized(self.size))]);
        }
        if let Some(link) = step["link"].as_str() {
            let link = Some(format!("discord://-/channels/{link}"));
            self.update(Message::Shell(crate::shell::Event::Heard(Heard::Launched { token: None, link })));
        }
        match step["card"].as_str() {
            Some("log") => self.update(Message::ExtraCard(crate::extra_cards::Event::Log)),
            Some("none") => self.update(Message::ExtraCard(crate::extra_cards::Event::Close)),
            Some(server) => {
                self.update(Message::ExtraCard(crate::extra_cards::Event::Server(server.into())));
            }
            None => {}
        }
        if step["move"].is_array() {
            let position = Self::at(&step["move"]);
            self.send(&[Event::Mouse(mouse::Event::CursorMoved { position })]);
        }
        if step["away"].as_bool() == Some(true) {
            self.send(&[Event::Mouse(mouse::Event::CursorLeft)]);
        }
        if step["click"].is_array() {
            let position = Self::at(&step["click"]);
            let button = match step["click"][2].as_str() {
                Some("right") => mouse::Button::Right,
                Some("middle") => mouse::Button::Middle,
                _ => mouse::Button::Left,
            };
            self.send(&[Event::Mouse(mouse::Event::CursorMoved { position })]);
            self.settle(Duration::from_millis(30));
            self.send(&[Event::Mouse(mouse::Event::ButtonPressed(button))]);
            self.send(&[Event::Mouse(mouse::Event::ButtonReleased(button))]);
        }
        if step["wheel"].is_array() {
            let position = Self::at(&step["wheel"]);
            let y = -step["wheel"][2].as_f64().unwrap_or(0.0) as f32;
            self.send(&[
                Event::Mouse(mouse::Event::CursorMoved { position }),
                Event::Mouse(mouse::Event::WheelScrolled { delta: mouse::ScrollDelta::Pixels { x: 0.0, y } }),
            ]);
        }
        if let Some(text) = step["type"].as_str() {
            let events: Vec<Event> = iced_test::simulator::typewrite(text).collect();
            self.send(&events);
        }
        if let Some(key) = step["key"].as_str() {
            use keyboard::key::Named;
            let named = match key {
                "Escape" => Named::Escape,
                "Enter" => Named::Enter,
                "Tab" => Named::Tab,
                "Backspace" => Named::Backspace,
                "ArrowUp" => Named::ArrowUp,
                "ArrowDown" => Named::ArrowDown,
                _ => Named::Shift,
            };
            let mut held = keyboard::Modifiers::empty();
            held.set(keyboard::Modifiers::CTRL, step["ctrl"].as_bool() == Some(true));
            held.set(keyboard::Modifiers::SHIFT, step["shift"].as_bool() == Some(true));
            let mut events: Vec<Event> = iced_test::simulator::tap_key(named, None).collect();
            for event in &mut events {
                if let Event::Keyboard(keyboard::Event::KeyPressed { modifiers, .. }) = event {
                    *modifiers = held;
                }
            }
            self.send(&events);
        }
        if let Some(wait) = step["wait"].as_u64() {
            self.settle(Duration::from_millis(wait));
        }
        if let Some(path) = step["shot"].as_str() {
            self.picture(path);
        }
        if step["texts"].as_bool() == Some(true) {
            return self.texts();
        }
        json!("ok")
    }
}

#[test]
#[ignore = "led by testing scripts beside Discord's own interface"]
fn run() {
    let port: u16 = std::env::var("YAPFAST_MIRROR").expect("YAPFAST_MIRROR").parse().expect("a port");
    // As `run` starts the window on the CPU.
    crate::renderer::choose(false);
    crate::pictures::install();
    crate::video::install();
    crate::frames::install();
    super::install_fonts();
    yapfast_core::i18n::pin_language(Some(yapfast_core::i18n::Language::ENGLISH));
    let folder = tempfile::tempdir_in(super::local()).expect("a folder");
    // Settings to start with, as `layout.json` keeps them.
    if let Ok(kept) = std::env::var("YAPFAST_MIRROR_LAYOUT") {
        std::fs::write(folder.path().join("layout.json"), kept).expect("layout.json");
    }
    let background = Arc::new(BackgroundRuntime::new().expect("runtime"));
    let handle = background.block_on(async { tokio::runtime::Handle::current() });
    crate::EXECUTOR.set(handle).ok();
    let mut client = Client::new(background, folder.path().into());
    let signed_out = std::env::var_os("YAPFAST_MIRROR_OUT").is_some();
    if yapfast_core::chat::can_restore(folder.path()) && !signed_out {
        client.dispatch(yapfast_core::application::Action::Restore);
    }
    let executor = <crate::Exec as iced_runtime::futures::Executor>::new().expect("the runtime");
    let renderer = executor
        .block_on(iced::Renderer::new(crate::fonts::REGULAR, iced::Pixels(16.0), Some("tiny-skia")))
        .expect("the renderer");
    let (sender, out) = channel::channel(4096);
    let runtime = Runtime::new(executor, sender);
    let (mut app, task) = runtime.enter(|| App::new(client, (1440, 900)));
    let id = window::Id::unique();
    app.shell.window = Some(id);
    app.shell.focused = true;
    app.shell.own_title_bar = true;
    app.sign_in.scans = signed_out;
    app.shell.frame = Size::new(1440.0, 900.0);
    let mut mirror = Mirror {
        app,
        runtime,
        out,
        renderer,
        cache: Some(user_interface::Cache::default()),
        size: Size::new(1440.0, 900.0),
        scale: 1.0,
        cursor: mouse::Cursor::Unavailable,
        clipboard: Clipboard(None),
        id,
    };
    mirror.run(task);
    mirror.track();
    // The steps come over a socket, one line of JSON each, answered in turn.
    let (steps, asked) = mpsc::channel::<(String, mpsc::Sender<String>)>();
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut answers = stream.try_clone().expect("the socket");
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let (reply, answer) = mpsc::channel();
                if steps.send((line, reply)).is_err() {
                    return;
                }
                let Ok(answer) = answer.recv() else { return };
                if writeln!(answers, "{answer}").is_err() {
                    break;
                }
            }
        }
    });
    println!("mirror on {port}");
    loop {
        mirror.settle(Duration::from_millis(1));
        match asked.recv_timeout(Duration::from_millis(15)) {
            Ok((line, reply)) => {
                let step: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                if step["quit"].as_bool() == Some(true) {
                    let _ = reply.send("bye".into());
                    return;
                }
                let answer = mirror.step(&step);
                let _ = reply.send(answer.to_string());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
    }
}
