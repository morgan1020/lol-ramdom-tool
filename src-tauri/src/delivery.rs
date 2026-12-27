//! One outbound request at a time. A queued draw cannot change its destination.
use crate::{discord, Reply};
use serde_json::{json, Value};
use std::{collections::VecDeque, sync::mpsc};

#[derive(Clone)]
struct Draw {
    round: String,
    results: Value,
    destination: String,
}

#[derive(Default)]
pub struct Delivery {
    queue: VecDeque<(Draw, Option<Reply>)>,
    active: Option<mpsc::Receiver<Result<(), String>>>,
    latest: Option<Draw>,
    pub status: Value,
    pub warning: String,
}

impl Delivery {
    pub fn busy(&self) -> bool {
        !self.queue.is_empty()
    }
    pub fn reset(&mut self) {
        self.active = None;
        self.queue.clear();
        self.latest = None;
        self.status = Value::Null;
        self.warning.clear();
    }

    pub fn manual(&mut self, results: Value, destination: String, reply: Reply) {
        if self.queue.len() >= 5 {
            let _ = reply.send(
                json!({"ok":false,"message":"Discord 等待傳送的結果過多，請手動複製本輪結果。"}),
            );
            return;
        }
        self.queue.push_back((
            Draw {
                round: String::new(),
                results,
                destination,
            },
            Some(reply),
        ));
    }

    pub fn submit(&mut self, settings: &Value, result: &Value) {
        let Some(destination) = settings["activeDestinationId"].as_str() else {
            return;
        };
        if settings["enabled"] != true {
            return;
        }
        let Some(round) = result["id"].as_str() else {
            return;
        };
        let item = Draw {
            round: round.into(),
            results: result["results"].clone(),
            destination: destination.into(),
        };
        self.add(item);
    }
    fn add(&mut self, item: Draw) {
        if self.queue.len() >= 5 {
            self.latest = None;
            self.status = json!({"state":"error","round":item.round,"message":"Discord 等待傳送的結果過多，請手動複製本輪結果。"});
            return;
        }
        self.status = json!({"state":"sending","round":item.round,"message":if self.busy() {"等待傳送到 Discord"} else {"正在傳送到 Discord"}});
        self.latest = Some(item.clone());
        self.queue.push_back((item, None));
    }
    pub fn retry(&mut self, round: &Value) -> bool {
        if self.busy() || self.status["retry"] != true || self.status["round"] != *round {
            return false;
        }
        if let Some(item) = self.latest.clone() {
            self.add(item);
            return true;
        }
        false
    }
    pub fn tick(&mut self, settings: impl FnOnce() -> Value, mock: bool) {
        if let Some(rx) = &self.active {
            let outcome = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("無法確認傳送結果，請查看 Discord 頻道。".into()),
            };
            self.active = None;
            let Some((item, reply)) = self.queue.pop_front() else {
                return;
            };
            if let Some(reply) = reply {
                let _ = reply.send(match outcome {
                    Ok(()) => json!({"ok":true,"value":null}),
                    Err(message) => json!({"ok":false,"message":message}),
                });
            } else if self.latest.as_ref().is_some_and(|v| v.round == item.round) {
                self.status = match outcome {
                    Ok(()) => {
                        json!({"state":"sent","round":item.round,"message":"已傳送，重抽會再送出"})
                    }
                    Err(message) => {
                        json!({"state":"error","retry":true,"message":message,"round":item.round})
                    }
                };
            } else if outcome.is_err() {
                self.warning = "先前一輪無法確認傳送結果，請查看 Discord 頻道。".into();
            }
        }
        if let Some((item, _)) = self.queue.front() {
            let item = item.clone();
            let private = settings();
            let (tx, rx) = mpsc::channel();
            self.active = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(discord::send(
                    &private,
                    &item.results,
                    &item.destination,
                    mock,
                ));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_and_overflow_never_replace_queued_draws() {
        let mut d = Delivery::default();
        let mut settings = json!({"enabled":false,"activeDestinationId":"a"});
        d.submit(&settings, &json!({"id":"disabled"}));
        assert!(!d.busy());
        settings["enabled"] = json!(true);
        for i in 0..6 {
            d.submit(&settings, &json!({"id":i.to_string()}));
        }
        assert_eq!(d.queue.len(), 5);
        assert_eq!(d.queue[0].0.round, "0");
        assert_eq!(d.queue[4].0.round, "4");
        assert_eq!(d.status["round"], "5");
        assert_eq!(d.status["state"], "error");
        assert!(!d.retry(&json!("5")));
        let (tx, rx) = mpsc::channel();
        d.manual(json!([]), "manual".into(), tx);
        assert_eq!(rx.try_recv().unwrap()["ok"], false);
    }

    #[test]
    fn late_failure_keeps_new_status_and_reset_drops_inflight_reply() {
        let mut d = Delivery::default();
        for id in ["old", "new"] {
            d.submit(
                &json!({"enabled":true,"activeDestinationId":id}),
                &json!({"id":id}),
            );
        }
        let (tx, rx) = mpsc::channel();
        d.active = Some(rx);
        tx.send(Err("mock".into())).unwrap();
        d.tick(|| Value::Null, true);
        assert!(!d.warning.is_empty());
        assert_eq!(d.status["round"], "new");
        assert_eq!(d.status["state"], "sending");
        assert_eq!(d.queue[0].0.destination, "new");
        d.reset();
        d.tick(|| panic!("unexpected send"), true);
        assert!(d.status.is_null() && !d.busy() && d.warning.is_empty());
    }

    #[test]
    fn lost_transport_reply_can_be_retried_only_once() {
        let mut d = Delivery::default();
        d.submit(
            &json!({"enabled":true,"activeDestinationId":"a"}),
            &json!({"id":"r","results":[1]}),
        );
        d.active = Some(mpsc::channel().1);
        d.tick(|| panic!("unexpected automatic retry"), true);
        assert_eq!(d.status["state"], "error");
        assert!(d.retry(&json!("r")));
        assert!(!d.retry(&json!("r")));
        assert_eq!(d.queue.len(), 1);
        assert_eq!(d.queue[0].0.results, json!([1]));
    }

    #[test]
    fn retry_is_scoped_to_the_original_destination_and_round() {
        let mut d = Delivery::default();
        d.submit(
            &json!({"enabled":true,"activeDestinationId":"123"}),
            &json!({"id":"r1","results":[]}),
        );
        assert!(!d.retry(&json!("r1")));
        d.queue.clear();
        d.status = json!({"retry":true,"round":"r1"});
        assert!(!d.retry(&json!("r2")));
        assert!(d.retry(&json!("r1")));
        assert_eq!(d.queue[0].0.destination, "123");
        d.reset();
        assert!(!d.retry(&json!("r1")));
    }
}
