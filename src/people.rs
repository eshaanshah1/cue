//! Who's on an invite, and how names read: "Priya", "PS", "Design team", "Priya, Rahul and
//! 2 others". The Swift app's `Person` and `Fmt`.

/// Someone invited to a meeting, or a suggestion for one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    pub email: String,
    pub name: Option<String>,
    /// accepted, tentative, declined or needsAction.
    pub status: Option<String>,
    pub is_self: bool,
    pub organizer: bool,
    pub optional: bool,
    /// A room or other bookable thing.
    pub resource: bool,
    /// The note left with a reply. Cue uses it to propose a new time.
    pub comment: Option<String>,
    /// A mailing list invited as one guest. Google doesn't say which guests are groups, so Cue
    /// asks Cloud Identity and fills this in after the events load.
    pub is_group: bool,
}

impl Person {
    pub fn new(email: impl Into<String>, name: Option<&str>) -> Person {
        Person { email: email.into(), name: name.map(str::to_owned), ..Person::default() }
    }

    /// An invite's demo guest: "Priya Shah" is priya.shah@browserstack.com.
    pub fn demo(name: &str) -> Person {
        Person::new(format!("{}@browserstack.com", name.to_lowercase().replace(' ', ".")), Some(name))
    }

    pub fn display(&self) -> String {
        match &self.name {
            Some(n) if !n.is_empty() => n.clone(),
            _ if self.is_group => group_name(&self.email),
            _ => self.email.clone(),
        }
    }

    pub fn first_name(&self) -> String {
        first_name(&self.display())
    }

    /// How a guest reads in a short list: a first name, or a group's whole name.
    pub fn short_name(&self) -> String {
        if self.is_group { self.display() } else { self.first_name() }
    }

    pub fn initials(&self) -> String {
        initials(&self.display())
    }

    pub fn same(&self, other: &Person) -> bool {
        self.email.eq_ignore_ascii_case(&other.email)
    }

    /// What the guest list says about them: Organiser, Group, Going, Maybe, Not going, Optional
    /// or Invited.
    pub fn role(&self) -> &'static str {
        if self.organizer {
            return "Organiser";
        }
        if self.is_group {
            return "Group";
        }
        match self.status.as_deref() {
            Some("accepted") => "Going",
            Some("tentative") => "Maybe",
            Some("declined") => "Not going",
            _ if self.optional => "Optional",
            _ => "Invited",
        }
    }
}

/// The part of an email before the @, dots as spaces: "priya.shah@x" reads "priya shah".
fn base(s: &str) -> String {
    match s.split_once('@') {
        Some((local, _)) => local.replace('.', " "),
        None => s.to_owned(),
    }
}

/// "Priya Shah" → "Priya"; "priya.shah@x.com" → "Priya".
pub fn first_name(s: &str) -> String {
    let b = base(s);
    match b.split_whitespace().next() {
        Some(w) => capitalized(w),
        None => s.to_owned(),
    }
}

/// "Priya Shah" → "PS".
pub fn initials(s: &str) -> String {
    base(s).split_whitespace().take(2).filter_map(|w| w.chars().next()).flat_map(char::to_uppercase).collect()
}

/// "design-team@…" → "Design team", for a group Google gave no name.
pub fn group_name(email: &str) -> String {
    let local = email.split('@').next().unwrap_or(email);
    let words = local.split(['.', '_', '-']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    capitalized(&words)
}

fn capitalized(w: &str) -> String {
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// "Priya", "Priya and Rahul", "Priya, Rahul and 1 other", "Priya, Rahul and 3 others".
pub fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, _] => format!("{a}, {b} and 1 other"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} others", rest.len()),
    }
}

/// People as a short list of their short names.
pub fn names(people: &[Person]) -> String {
    list(&people.iter().map(Person::short_name).collect::<Vec<_>>())
}

/// The contact `q` (lowercase) names: their whole name, their first name, or (three letters on)
/// the start of their name or email.
pub fn find<'a>(q: &str, contacts: &'a [Person]) -> Option<&'a Person> {
    if q.chars().count() < 2 {
        return None;
    }
    contacts.iter().find(|p| {
        let name = p.name.as_deref().unwrap_or("").to_lowercase();
        let local = p.email.to_lowercase().split('@').next().unwrap_or("").to_owned();
        name == q || name.starts_with(&format!("{q} ")) || (q.chars().count() >= 3 && (name.starts_with(q) || local.starts_with(q)))
    })
}

/// The guest list as Cue shows it: organiser first, then everyone else, you last.
pub fn sorted(people: &[Person]) -> Vec<&Person> {
    let mut out: Vec<&Person> = people.iter().collect();
    out.sort_by_key(|p| (!p.organizer, p.is_self));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_short() {
        assert_eq!(first_name("Priya Shah"), "Priya");
        assert_eq!(first_name("priya.shah@browserstack.com"), "Priya");
        assert_eq!(initials("Priya Shah"), "PS");
        assert_eq!(initials("rahul@x.com"), "R");
        assert_eq!(group_name("design-team@x.com"), "Design team");
        assert_eq!(group_name("mobile_platform.all@x.com"), "Mobile platform all");
        let n = |v: &[&str]| list(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(n(&["A"]), "A");
        assert_eq!(n(&["A", "B"]), "A and B");
        assert_eq!(n(&["A", "B", "C"]), "A, B and 1 other");
        assert_eq!(n(&["A", "B", "C", "D", "E"]), "A, B and 3 others");
    }

    #[test]
    fn groups_read_by_their_name() {
        let mut g = Person::new("design-team@x.com", None);
        assert_eq!(g.display(), "design-team@x.com");
        g.is_group = true;
        assert_eq!(g.display(), "Design team");
        assert_eq!(g.short_name(), "Design team");
        assert_eq!(g.role(), "Group");
    }

    #[test]
    fn contacts_match_by_name_or_email() {
        let all = vec![Person::demo("Priya Shah"), Person::demo("Rahul Kumar"), Person::new("sanket@x.com", None)];
        assert_eq!(find("priya", &all).unwrap().email, "priya.shah@browserstack.com");
        assert_eq!(find("priya shah", &all).unwrap().email, "priya.shah@browserstack.com");
        assert_eq!(find("rah", &all).unwrap().email, "rahul.kumar@browserstack.com");
        assert_eq!(find("san", &all).unwrap().email, "sanket@x.com");
        assert!(find("pr", &all).is_none());
        assert!(find("zed", &all).is_none());
    }

    #[test]
    fn organiser_first_you_last() {
        let mut you = Person::new("me@x.com", None);
        you.is_self = true;
        let mut org = Person::demo("Rahul Kumar");
        org.organizer = true;
        let all = vec![you, Person::demo("Priya Shah"), org];
        let s: Vec<_> = sorted(&all).iter().map(|p| p.email.clone()).collect();
        assert_eq!(s, ["rahul.kumar@browserstack.com", "priya.shah@browserstack.com", "me@x.com"]);
    }
}
