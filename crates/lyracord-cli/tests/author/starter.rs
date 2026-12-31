//! What an ordinary plugin prepares when it starts: tables, sorting, parsing and text.
use lyracord_sdk::{MessageSend, Plugin, Verdict, export, log};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
struct Starter {
    words: HashMap<String, usize>,
}

#[export]
impl Plugin for Starter {
    fn enable(&mut self) {
        let list: Vec<String> = (0..2000_u32)
            .map(|n| format!("{}-{n}", n.wrapping_mul(2_654_435_761)))
            .collect();
        let mut sorted = list.clone();
        sorted.sort();
        self.words = sorted.into_iter().zip(0..).collect();
        let parsed: BTreeMap<u32, &str> = list
            .iter()
            .filter_map(|word| word.split_once('-'))
            .map(|(value, number)| (number.parse().unwrap(), value))
            .collect();
        assert_eq!(parsed.len(), self.words.len());
        log(&format!("ready: {} words", self.words.len()));
    }

    fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {
        match self.words.get(&message.text) {
            Some(place) => Verdict::Replace(place.to_string()),
            None => Verdict::Pass,
        }
    }
}
