//! Sample data for `--demo`: lets the UI run without an account.
//! Built as a synthetic history and folded like real data, so it exercises
//! the same model and views.

use chrono::{Duration, NaiveDate};
use serde_json::{Value, json};
use things_core::{
    dates::day_to_wire,
    fold::{State, fold_item},
};

pub fn state(today: NaiveDate) -> State {
    let day = |offset: i64| day_to_wire(today + Duration::days(offset));
    let now = chrono::Utc::now().timestamp() as f64;
    let task = |id: &str, title: &str, extra: Value| -> Value {
        let mut p = json!({"tt": title, "tp": 0, "ss": 0, "st": 1, "cd": now - 86_400.0 * 3.0, "md": now - 3600.0, "ix": 0});
        for (k, v) in extra.as_object().expect("object") {
            p[k] = v.clone();
        }
        json!({ id: {"t": 0, "e": "Task7", "p": p} })
    };
    let notes = |text: &str| things_cloud::notes::full_text_value(text);

    let items = vec![
        json!({"area-home": {"t":0,"e":"Area3","p":{"tt":"Home","ix":1}}}),
        json!({"area-work": {"t":0,"e":"Area3","p":{"tt":"Work","ix":2}}}),
        json!({"tag-errand": {"t":0,"e":"Tag4","p":{"tt":"Errand","ix":1}}}),
        json!({"tag-calls": {"t":0,"e":"Tag4","p":{"tt":"Calls","ix":2}}}),
        json!({"tag-focus": {"t":0,"e":"Tag4","p":{"tt":"Deep work","ix":3}}}),
        task("p-kitchen", "Kitchen renovation", json!({"tp":1,"ar":["area-home"],"ix":1,"dd":day(20),
            "nt": notes("Budget is in the shared sheet: https://example.com/kitchen-budget")})),
        task("p-launch", "Q4 product launch", json!({"tp":1,"ar":["area-work"],"ix":1})),
        task("p-trip", "Lisbon trip", json!({"tp":1,"ix":1,"st":1})),
        task("p-garden", "Garden ideas", json!({"tp":1,"ar":["area-home"],"st":2,"ix":2})),
        task("h-shop", "Shopping", json!({"tp":2,"pr":["p-kitchen"],"ix":10})),
        task("h-install", "Installation", json!({"tp":2,"pr":["p-kitchen"],"ix":20})),
        task("h-prep", "Preparation", json!({"tp":2,"pr":["p-launch"],"ix":10})),
        // Inbox
        task("i1", "Look into standing desks", json!({"st":0,"ix":1})),
        task("i2", "Book recommendation from Sam", json!({"st":0,"ix":2,"nt":notes("\"The Mom Test\"")})),
        // Today
        task("t1", "Review launch checklist", json!({"sr":day(0),"tir":day(0),"ti":1,"pr":["p-launch"],"tg":["tag-focus"],"dd":day(1)})),
        task("t2", "Call the plumber", json!({"sr":day(0),"tir":day(0),"ti":2,"agr":["h-install"],"tg":["tag-calls"],"ato":10*3600})),
        task("t3", "Pick up dry cleaning", json!({"sr":day(-1),"tir":day(-1),"ti":3,"ar":["area-home"],"tg":["tag-errand"]})),
        task("t4", "Write release notes", json!({"sr":day(0),"tir":day(0),"ti":4,"agr":["h-prep"],
            "nt": notes("Cover the new sync engine and offline mode.\nDraft: https://example.com/notes")})),
        task("t5", "Water the plants", json!({"sr":day(0),"tir":day(0),"sb":1,"rt":["rep-plants"]})),
        task("t6", "Plan weekend hike", json!({"sr":day(0),"tir":day(0),"sb":1})),
        task("rep-plants", "Water the plants", json!({"rr":{"tp":0,"fu":16,"fa":2},"sr":day(2)})),
        // Project tasks
        task("k1", "Measure cabinet space", json!({"pr":["p-kitchen"],"ix":1})),
        task("k2", "Choose countertop", json!({"agr":["h-shop"],"ix":1,"tg":["tag-errand"]})),
        task("k3", "Order tiles", json!({"agr":["h-shop"],"ix":2,"st":2,"sr":day(3)})),
        task("k4", "Schedule electrician", json!({"agr":["h-install"],"ix":1})),
        task("k5", "Remove old cabinets", json!({"agr":["h-install"],"ix":2,"ss":3,"sp":now - 86_400.0})),
        task("l1", "Finalize pricing page", json!({"agr":["h-prep"],"ix":1,"dd":day(4)})),
        task("l2", "Brief the support team", json!({"pr":["p-launch"],"ix":2})),
        task("tr1", "Renew passport", json!({"pr":["p-trip"],"ix":1,"dd":day(30)})),
        task("tr2", "Find a hotel near Alfama", json!({"pr":["p-trip"],"ix":2})),
        // Upcoming
        task("u1", "Dentist appointment", json!({"st":2,"sr":day(2),"ar":["area-home"],"ato":9*3600})),
        task("u2", "Quarterly review", json!({"st":2,"sr":day(5),"ar":["area-work"]})),
        task("u3", "Car service", json!({"st":2,"sr":day(45)})),
        // Anytime / Someday
        task("a1", "Back up photo library", json!({"ar":["area-home"],"ix":1})),
        task("a2", "Clean up shared drive", json!({"ar":["area-work"],"ix":1})),
        task("s1", "Learn to make sourdough", json!({"st":2,"ix":1})),
        task("s2", "Raised beds for tomatoes", json!({"pr":["p-garden"],"st":2})),
        // Logbook and Trash
        task("d1", "Send invoice", json!({"ss":3,"sp":now - 3600.0,"ar":["area-work"]})),
        task("d2", "Return library books", json!({"ss":3,"sp":now - 86_400.0 * 2.0,"tg":["tag-errand"]})),
        task("d3", "Old idea", json!({"ss":2,"sp":now - 86_400.0 * 40.0})),
        task("x1", "Duplicate task", json!({"tr":true})),
        json!({"c1": {"t":0,"e":"ChecklistItem3","p":{"tt":"Shipping notes","ss":3,"ts":["t1"],"ix":1}}}),
        json!({"c2": {"t":0,"e":"ChecklistItem3","p":{"tt":"Docs links","ss":0,"ts":["t1"],"ix":2}}}),
        json!({"c3": {"t":0,"e":"ChecklistItem3","p":{"tt":"Rollback plan","ss":0,"ts":["t1"],"ix":3}}}),
    ];

    let mut items = items;
    // THINGS_WIN_DEMO_REMINDER=1 adds a reminder ~40 s after launch, to try toasts.
    if std::env::var_os("THINGS_WIN_DEMO_REMINDER").is_some() {
        let local = chrono::Local::now();
        let since_midnight = local.time().signed_duration_since(chrono::NaiveTime::MIN).num_seconds();
        items.push(task("demo-reminder", "Demo reminder: stretch your legs", json!({"sr":day(0),"tir":day(0),"ato":since_midnight + 40})));
    }

    let mut state = State::new();
    for item in &items {
        fold_item(&mut state, item);
    }
    state
}
