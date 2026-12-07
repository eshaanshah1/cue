//! Who you might invite: people from your recent meetings, everyone in your Workspace directory
//! (the People API), and which guests are mailing lists (Cloud Identity). Both APIs have to be
//! enabled on the OAuth client's project; without them Cue still knows your recent people.

use std::collections::HashMap;

use serde::Deserialize;

use super::{GoogleError, enc, events_with, get, request};
use crate::clock::{self, Time};
use crate::people::Person;

/// People on your primary calendar's events from 60 days back to 14 ahead, most often met first.
pub fn recent(calendar_id: &str, now: Time, token: &str) -> Result<Vec<Person>, GoogleError> {
    let from = clock::add_days(now, -60);
    let to = clock::add_days(now, 14);
    let events = events_with(calendar_id, from, to, token, "attendees(email,displayName,self,resource)")?;
    let mut counts: HashMap<String, (Person, usize)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for e in &events {
        for a in e.attendees.as_deref().unwrap_or_default() {
            if a.is_self == Some(true) || a.resource == Some(true) {
                continue;
            }
            let Some(email) = a.email.as_deref().map(str::to_lowercase).filter(|e| !e.contains("calendar.google.com")) else { continue };
            let entry = counts.entry(email.clone()).or_insert_with(|| {
                order.push(email.clone());
                (Person::new(email.clone(), None), 0)
            });
            if entry.0.name.is_none() {
                entry.0.name = a.display_name.clone();
            }
            entry.1 += 1;
        }
    }
    let mut out: Vec<(Person, usize)> = order.into_iter().filter_map(|e| counts.remove(&e)).collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.1));
    Ok(out.into_iter().map(|(p, _)| p).collect())
}

/// Everyone in your Workspace directory (up to 30 pages of 1000).
pub fn directory(token: &str) -> Result<Vec<Person>, GoogleError> {
    #[derive(Deserialize)]
    struct Name {
        #[serde(rename = "displayName")]
        display_name: Option<String>,
    }
    #[derive(Deserialize)]
    struct Email {
        value: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct P {
        names: Option<Vec<Name>>,
        email_addresses: Option<Vec<Email>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Page {
        people: Option<Vec<P>>,
        next_page_token: Option<String>,
    }
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;
    for _ in 0..30 {
        let mut url = "https://people.googleapis.com/v1/people:listDirectoryPeople?readMask=names,emailAddresses&sources=DIRECTORY_SOURCE_TYPE_DOMAIN_PROFILE&pageSize=1000".to_owned();
        if let Some(t) = &page_token {
            url.push_str(&format!("&pageToken={}", enc(t)));
        }
        let page: Page = get(&url, token)?;
        for p in page.people.unwrap_or_default() {
            let Some(email) = p.email_addresses.and_then(|e| e.into_iter().next()).and_then(|e| e.value) else { continue };
            let name = p.names.and_then(|n| n.into_iter().next()).and_then(|n| n.display_name);
            out.push(Person::new(email.to_lowercase(), name.as_deref()));
        }
        page_token = page.next_page_token;
        if page_token.is_none() {
            break;
        }
    }
    Ok(out)
}

/// Whether an address is a Google Group. `None` when Google won't say, usually because the
/// Cloud Identity API is off.
pub fn is_group(email: &str, token: &str) -> Option<bool> {
    let url = format!("https://cloudidentity.googleapis.com/v1/groups:lookup?groupKey.id={}", enc(email));
    let (status, body) = request("GET", &url, None, token).ok()?;
    group_answer(status, &body)
}

/// A person, or a group hidden from you, both come back as 403 with Error(2028) ("Permission
/// denied for resource … (or it may not exist)"); a disabled API or a missing scope is a
/// different 403.
fn group_answer(status: u16, body: &str) -> Option<bool> {
    match status {
        200 => Some(true),
        404 => Some(false),
        403 if body.contains("Error(2028)") => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_lookups_read_googles_answers() {
        assert_eq!(group_answer(200, "{}"), Some(true));
        assert_eq!(group_answer(404, ""), Some(false));
        assert_eq!(group_answer(403, r#"{"error":{"message":"Error(2028): Permission denied for resource groups/x (or it may not exist)."}}"#), Some(false));
        assert_eq!(group_answer(403, r#"{"error":{"status":"PERMISSION_DENIED","message":"Cloud Identity API has not been used"}}"#), None);
        assert_eq!(group_answer(500, ""), None);
    }
}
