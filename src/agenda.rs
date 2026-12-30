//! What the calendar of MSN keeps: appointments and to-dos, in a file on this PC and nowhere else. What is in them is
//! the matter of the page, `src/files/msn-calendar.html`.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::{pins, shelf};

pub fn file() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(shelf::NAME).join("calendar.json")
}

fn read(file: &Path) -> Result<Map<String, Value>, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e.to_string()),
    };
    serde_json::from_str(&text).map_err(|e| format!("{} is damaged ({e})", file.display()))
}

/// Changes one thing, unless `change` is empty, and returns all. A file that can't be read is never written over.
fn work(file: &Path, change: &str) -> Result<Map<String, Value>, String> {
    let mut all = read(file)?;
    if !change.is_empty() {
        let mut change: Value = serde_json::from_str(change).map_err(|e| e.to_string())?;
        let id = change["id"].as_str().filter(|i| !i.is_empty()).ok_or("no name")?.to_string();
        match change["item"].take() {
            Value::Null => _ = all.remove(&id),
            item @ Value::Object(_) => _ = all.insert(id, item),
            _ => return Err("not an appointment".into()),
        }
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        pins::keep(file, &text).map_err(|e| e.to_string())?;
    }
    Ok(all)
}

/// An appointment of today or tomorrow, for the sidebar.
#[derive(Clone, PartialEq, Debug)]
pub struct Due {
    pub id: String,
    pub title: String,
    pub tomorrow: bool,
    /// Minutes since midnight. `None` if it takes the whole day.
    pub time: Option<(u64, u64)>,
}

impl Due {
    pub fn is_over(&self, minute: u64) -> bool {
        !self.tomorrow && self.time.is_some_and(|t| t.1 <= minute)
    }

    pub fn is_now(&self, minute: u64) -> bool {
        !self.tomorrow && self.time.is_some_and(|t| (t.0..t.1).contains(&minute))
    }

    /// When it begins, as short as possible: "2pm", "11:30am".
    pub fn starts(&self) -> Option<String> {
        self.time.map(|(from, _)| {
            let (hour, minute) = (from / 60 % 24, from % 60);
            let minute = if minute == 0 { String::new() } else { format!(":{minute:02}") };
            format!("{}{minute}{}", (hour + 11) % 12 + 1, if hour < 12 { "am" } else { "pm" })
        })
    }
}

/// The appointments of this day, as `shelf::day` counts them, and the one after it. `None` if the file can't be read.
pub fn due(today: u64) -> Option<Vec<Due>> {
    read(&file()).ok().map(|all| soon(&all, today))
}

fn soon(all: &Map<String, Value>, today: u64) -> Vec<Due> {
    let day = |i: &Value| {
        let mut parts = i["day"].as_str()?.split('-').map(|n| n.parse().ok());
        Some(shelf::day(parts.next()??, parts.next()??, parts.next()??))
    };
    let mut due: Vec<Due> = all
        .iter()
        .filter(|(_, i)| i["kind"] == "date")
        .filter_map(|(id, i)| {
            let day = day(i).filter(|d| (today..today + 2).contains(d))?;
            let time = i["from"].as_u64().zip(i["to"].as_u64());
            Some(Due { id: id.clone(), title: i["title"].as_str()?.into(), tomorrow: day > today, time })
        })
        .collect();
    due.sort_by(|a, b| (a.tomorrow, a.time, &a.title).cmp(&(b.tomorrow, b.time, &b.title)));
    due
}

/// How many lines these take, with one above each day.
pub fn lines(due: &[Due]) -> usize {
    due.len() + due.iter().any(|d| !d.tomorrow) as usize + due.iter().any(|d| d.tomorrow) as usize
}

/// What fits into so many lines, three or more, and how many others there are. Those that are over go first.
pub fn fitting(due: &[Due], rows: usize, minute: u64) -> (Vec<Due>, usize) {
    let (mut due, mut more) = (due.to_vec(), 0);
    while lines(&due) + (more > 0) as usize > rows && !due.is_empty() {
        if let Some(i) = due.iter().position(|d| d.is_over(minute)) {
            due.remove(i);
        } else {
            due.pop();
            more += 1;
        }
    }
    (due, more)
}

/// What the page is told after it asked for `change`.
pub fn answer(change: &str) -> String {
    let change = change.trim();
    // The page may have asked for all just before a change, and must not take one answer for the other.
    let changes = !change.is_empty();
    match work(&file(), change) {
        Ok(items) => json!({ "of": "calendar", "changes": changes, "items": items }),
        Err(error) => json!({ "of": "calendar", "changes": changes, "error": error }),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_and_tomorrow_are_due() {
        let i = |day: &str, title: &str, from: Value, to: Value| json!({ "kind": "date", "day": day, "title": title, "from": from, "to": to });
        let all = json!({
            "a": i("2026-12-31", "Lunch", json!(720), json!(780)),
            "b": i("2026-12-31", "Early", json!(0), json!(30)),
            "c": i("2027-01-01", "New Year", Value::Null, Value::Null),
            "d": i("2027-01-02", "Too late", json!(60), json!(90)),
            "e": i("2026-12-30", "Too early", json!(60), json!(90)),
            "f": { "kind": "todo", "day": "2026-12-31", "title": "Stamps", "done": false },
            "g": i("nonsense", "?", json!(1), json!(2)),
            "h": i("2026-12-31", "Dinner", json!(1110), json!(1440)),
            "i": 5,
        });
        let due = soon(all.as_object().unwrap(), shelf::day(2026, 12, 31));
        let names = |d: &[Due]| d.iter().map(|d| d.title.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(names(&due), "Early Lunch Dinner New Year");
        assert_eq!(due.iter().map(|d| d.starts().unwrap_or_default()).collect::<Vec<_>>(), ["12am", "12pm", "6:30pm", ""]);
        assert!(due[0].is_over(30) && due[1].is_now(720) && !due[1].is_now(780) && !due[3].is_over(1439));
        // What is over makes room first, and the rest is counted.
        assert_eq!(lines(&due), 6);
        let fits = |rows| fitting(&due, rows, 700);
        assert_eq!((names(&fits(6).0), fits(6).1), ("Early Lunch Dinner New Year".into(), 0));
        assert_eq!((names(&fits(5).0), fits(5).1), ("Lunch Dinner New Year".into(), 0));
        assert_eq!((names(&fits(4).0), fits(4).1), ("Lunch Dinner".into(), 1));
        assert_eq!((names(&fits(3).0), fits(3).1), ("Lunch".into(), 2));
    }

    #[test]
    fn appointments_are_kept() {
        let folder = std::env::temp_dir().join(format!("longdays-agenda-{}", std::process::id()));
        let file = folder.join("calendar.json");
        assert!(work(&file, "").unwrap().is_empty() && !file.exists());
        work(&file, r#"{"id":"a","item":{"title":"Zahnärztin \"Süß\"","from":660}}"#).unwrap();
        work(&file, r#"{"id":"b","item":{"title":"Dinner"}}"#).unwrap();
        // A change of one leaves the other as it is.
        let all = work(&file, r#"{"id":"a","item":{"title":"Later","from":700}}"#).unwrap();
        assert_eq!((all.len(), &all["a"]["from"], &all["b"]["title"]), (2, &json!(700), &json!("Dinner")));
        assert_eq!(work(&file, "").unwrap(), all);
        assert_eq!(work(&file, r#"{"id":"a","item":null}"#).unwrap().len(), 1);
        for wrong in ["{", r#"{"item":{}}"#, r#"{"id":"b","item":5}"#] {
            assert!(work(&file, wrong).is_err(), "{wrong}");
        }
        assert_eq!(work(&file, "").unwrap().len(), 1);
        // Half a file stays for the user to save.
        std::fs::write(&file, "{\"b\": {").unwrap();
        assert!(work(&file, r#"{"id":"c","item":{}}"#).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"b\": {");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
