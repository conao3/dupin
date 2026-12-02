use std::collections::{BTreeMap, HashMap};

use dupin_broker::{Generation, PackageId};
use dupin_extension_host::held_link;

const MAX_HELD: usize = 1024;

#[derive(Default)]
pub(crate) struct Held {
    last: u64,
    numbers: HashMap<(PackageId, Generation, String), u64>,
    links: BTreeMap<u64, Entry>,
}

struct Entry {
    package: PackageId,
    url: String,
    generation: Generation,
}

impl Held {
    pub(crate) fn hold(&mut self, package: &PackageId, generation: Generation, url: String) -> String {
        let key = (package.clone(), generation, url);
        if let Some(&number) = self.numbers.get(&key) {
            return held_link(number);
        }
        while self.links.len() >= MAX_HELD {
            let Some((_, oldest)) = self.links.pop_first() else {
                break;
            };
            self.numbers
                .remove(&(oldest.package, oldest.generation, oldest.url));
        }
        self.last += 1;
        let (package, generation, url) = key;
        self.numbers
            .insert((package.clone(), generation, url.clone()), self.last);
        self.links.insert(
            self.last,
            Entry {
                package,
                url,
                generation,
            },
        );
        held_link(self.last)
    }

    pub(crate) fn resolve(&self, package: &PackageId, generation: Generation, link: &str) -> Option<&str> {
        let number: u64 = link.strip_prefix("held://")?.parse().ok()?;
        self.links
            .get(&number)
            .filter(|entry| entry.package == *package && entry.generation == generation)
            .map(|entry| entry.url.as_str())
    }
}
