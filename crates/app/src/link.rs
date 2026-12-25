//! The connection to the earbuds, as the rest of the app sees it.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use nothing_kit::sim::SimEarbuds;

#[derive(Debug)]
pub enum LinkEvent {
    /// Earbuds the control channel is being opened to, or None when there are none.
    Connecting(Option<String>),
    Connected {
        name: String,
        address: String,
    },
    Data(Vec<u8>),
    Disconnected,
}

/// Called from a background thread.
pub type Events = Box<dyn Fn(LinkEvent) + Send>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    pub name: String,
    pub address: String,
}

pub trait Link {
    fn write(&self, bytes: Vec<u8>);
    /// Paired earbuds that aren't connected.
    fn paired(&self) -> Vec<Paired>;
    /// Starts connecting; false when that isn't possible from here.
    fn connect_paired(&self, address: &str) -> bool;
    /// Close the channel properly so the earbuds accept a new one next launch.
    fn stop(&mut self);
}

/// Simulated earbuds for `--demo`.
pub struct DemoLink {
    to_buds: Sender<Vec<u8>>,
}

impl DemoLink {
    pub fn start(name: String, events: Events) -> Self {
        let (to_buds, inbox) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buds = SimEarbuds::new(&name);
            events(LinkEvent::Connecting(Some(name.clone())));
            std::thread::sleep(Duration::from_millis(1_200));
            events(LinkEvent::Connected { name, address: "2C:BE:EB:00:00:01".into() });
            let mut pending: Vec<(Instant, Vec<u8>)> = Vec::new();
            loop {
                let now = Instant::now();
                pending.retain(|(at, bytes)| {
                    if *at <= now {
                        events(LinkEvent::Data(bytes.clone()));
                    }
                    *at > now
                });
                let wait = pending.iter().map(|(at, _)| *at - now).min().unwrap_or(Duration::from_secs(60));
                match inbox.recv_timeout(wait) {
                    Ok(bytes) => {
                        let now = Instant::now();
                        let replies = buds.receive(&bytes).into_iter();
                        pending.extend(replies.map(|(ms, b)| (now + Duration::from_millis(ms), b)));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { to_buds }
    }
}

impl Link for DemoLink {
    fn write(&self, bytes: Vec<u8>) {
        let _ = self.to_buds.send(bytes);
    }

    fn paired(&self) -> Vec<Paired> {
        vec![Paired { name: "CMF Buds Pro 2".into(), address: "2C:BE:EB:00:00:02".into() }]
    }

    fn connect_paired(&self, _address: &str) -> bool {
        true
    }

    fn stop(&mut self) {}
}
