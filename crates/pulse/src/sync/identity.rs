//! Contributor identities: email hashing, GitHub noreply addresses, and profile merging.

use std::collections::HashMap;

use pulse_core::state::{CompanyObservation, Contributor, OrganizationObservation};
use pulse_core::time::Ts;
use sha2::{Digest, Sha256};

use crate::config::{classify_github_account, hex};

/// Emails are never stored; commits keep this truncated SHA-256 of the lowercased address.
pub fn email_hash(email: &str) -> String {
    let normalized = email.trim().to_lowercase();
    if normalized.is_empty() {
        return String::new();
    }
    hex(&Sha256::digest(normalized.as_bytes()))[..32].to_string()
}

/// Free email providers: their domains say nothing about an employer.
const FREE_MAIL_DOMAINS: &[&str] = &[
    "126.com",
    "163.com",
    "aol.com",
    "fastmail.com",
    "foxmail.com",
    "gmail.com",
    "gmx.com",
    "gmx.de",
    "gmx.net",
    "googlemail.com",
    "hey.com",
    "hotmail.com",
    "icloud.com",
    "live.com",
    "mac.com",
    "mail.com",
    "mail.ru",
    "me.com",
    "msn.com",
    "naver.com",
    "outlook.com",
    "pm.me",
    "proton.me",
    "protonmail.com",
    "qq.com",
    "sina.com",
    "tutanota.com",
    "web.de",
    "yahoo.com",
    "yandex.com",
    "yandex.ru",
    "ymail.com",
    "zoho.com",
];

/// The lowercased domain of a corporate email address, or empty for free-mail,
/// noreply, and malformed addresses. Only this domain is stored, never the address.
pub fn corporate_domain(email: &str) -> String {
    let Some((local, domain)) = email.trim().rsplit_once('@') else {
        return String::new();
    };
    let domain = domain.trim_end_matches('.').to_lowercase();
    let free = FREE_MAIL_DOMAINS.iter().any(|d| domain == *d)
        || domain.starts_with("yahoo.")
        || domain.starts_with("hotmail.")
        || domain.starts_with("outlook.")
        || domain.starts_with("live.");
    let noreply = domain == "github.com"
        || domain.ends_with(".github.com")
        || domain.ends_with("noreply.github.com")
        || local.to_lowercase().contains("noreply")
        || domain == "localhost"
        || domain.ends_with(".local")
        || domain.ends_with(".localdomain");
    // Placeholder and alumni addresses say nothing about an employer.
    let placeholder = ["example.com", "example.org", "example.net"].contains(&domain.as_str())
        || [".test", ".invalid", ".example"].iter().any(|suffix| domain.ends_with(suffix))
        || domain.split('.').any(|label| label == "alumni" || label == "alum");
    let valid_domain = domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && domain.rsplit('.').next().is_some_and(|tld| {
            (tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()))
                || (tld.len() > 4 && tld.starts_with("xn--"))
        });
    if local.is_empty() || free || noreply || placeholder || !valid_domain {
        return String::new();
    }
    domain
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Noreply {
    /// `<id>+<login>@users.noreply.github.com`
    WithId { id: String, login: String },
    /// `<login>@users.noreply.github.com` (older accounts)
    LoginOnly { login: String },
}

pub fn parse_noreply(email: &str) -> Option<Noreply> {
    let email = email.trim();
    let (local, domain) = email.rsplit_once('@')?;
    if !domain.eq_ignore_ascii_case("users.noreply.github.com") || local.is_empty() {
        return None;
    }
    if let Some((id, login)) = local.split_once('+')
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && !login.is_empty()
    {
        return Some(Noreply::WithId { id: id.to_string(), login: login.to_string() });
    }
    Some(Noreply::LoginOnly { login: local.to_string() })
}

/// Account details from a GitHub payload, before merging into the stored row.
#[derive(Clone, Debug, Default)]
pub struct Account {
    pub database_id: i64,
    pub login: String,
    /// `User`, `Bot`, ...; empty when unknown.
    pub account_type: String,
    pub name: Option<String>,
    pub company: Option<String>,
    pub url: Option<String>,
    /// Public organization logins, only from full profile lookups.
    pub organizations: Option<Vec<String>>,
}

impl Account {
    pub fn contributor_id(&self) -> String {
        format!("github:{}", self.database_id)
    }

    /// A contributor row as seen in an activity payload (pull request author,
    /// commit author lookup, or noreply address).
    pub fn to_contributor(&self, observed_at: Ts, identity_rules: &HashMap<String, String>) -> Contributor {
        let (identity_kind, identity_kind_source) =
            classify_github_account(&self.login, &self.account_type, identity_rules);
        let name = self.name.as_deref().map(str::trim).unwrap_or("");
        let is_bot = identity_kind == "BOT"
            || self.account_type.eq_ignore_ascii_case("bot")
            || self.login.to_lowercase().ends_with("[bot]");
        Contributor {
            id: self.contributor_id(),
            provider: "GITHUB".into(),
            provider_user_id: self.database_id.to_string(),
            login: self.login.clone(),
            display_name: if name.is_empty() { self.login.clone() } else { name.to_string() },
            profile_url: self
                .url
                .clone()
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| format!("https://github.com/{}", self.login)),
            is_bot,
            profile_company: self.company.as_deref().unwrap_or("").trim().to_string(),
            profile_observed_at: Some(observed_at),
            profile_checked_at: None,
            identity_kind,
            identity_kind_source,
            profile_name_checked: !name.is_empty(),
            profile_company_history: Vec::new(),
            organizations: Vec::new(),
            organization_history: Vec::new(),
        }
    }
}

/// Merge an activity payload into the stored row: an enriched display name, the
/// company, and its observation history only change through a full profile refresh.
pub fn merge_contributor(old: Option<&Contributor>, update: Contributor) -> Contributor {
    let Some(old) = old else {
        return update;
    };
    let mut row = old.clone();
    let login =
        if update.login.trim().is_empty() { old.login.trim().to_string() } else { update.login.trim().to_string() };
    let display_name = update.display_name.trim();
    row.display_name = if display_name.is_empty() || display_name.eq_ignore_ascii_case(&login) {
        let old_display = old.display_name.trim();
        if !old_display.is_empty() && !old.login.is_empty() && !old_display.eq_ignore_ascii_case(old.login.trim()) {
            old_display.to_string()
        } else if !login.is_empty() {
            login.clone()
        } else {
            old_display.to_string()
        }
    } else {
        display_name.to_string()
    };
    if !row.login.eq_ignore_ascii_case(&login) {
        row.profile_checked_at = None;
    }
    row.login = login;
    if !update.profile_url.is_empty() {
        row.profile_url = update.profile_url;
    }
    if !update.identity_kind.is_empty() && update.identity_kind != "UNKNOWN" {
        let protected = matches!(row.identity_kind_source.as_str(), "BOT_NAME_HEURISTIC" | "BOT_EMAIL_HEURISTIC");
        let allow_override =
            !protected || update.identity_kind_source == "CATALOG_RULE" || update.identity_kind == "BOT";
        if allow_override {
            row.identity_kind = update.identity_kind;
            row.identity_kind_source = update.identity_kind_source;
            row.is_bot = update.is_bot || row.identity_kind == "BOT";
        }
    }
    if row.provider.is_empty() {
        row.provider = update.provider;
    }
    if row.provider_user_id.is_empty() {
        row.provider_user_id = update.provider_user_id;
    }
    row
}

/// Insert or merge an activity payload into `contributors`.
pub fn upsert_contributor(
    contributors: &mut Vec<Contributor>,
    index: &mut HashMap<String, usize>,
    update: Contributor,
) {
    match index.get(&update.id) {
        Some(&position) => {
            let merged = merge_contributor(Some(&contributors[position]), update);
            contributors[position] = merged;
        }
        None => {
            index.insert(update.id.clone(), contributors.len());
            contributors.push(update);
        }
    }
}

/// Apply a full public profile lookup.
pub fn apply_profile(row: &mut Contributor, profile: &Account, observed_at: Ts) {
    let name = profile.name.as_deref().unwrap_or("").trim().to_string();
    if !profile.login.is_empty() {
        row.login = profile.login.clone();
    }
    row.display_name = if name.is_empty() { row.login.clone() } else { name };
    if let Some(url) = profile.url.as_deref().filter(|u| !u.is_empty()) {
        row.profile_url = url.to_string();
    }
    // A successful lookup always reports the company; null means explicitly cleared.
    if row.profile_company_history.is_empty()
        && row.profile_name_checked
        && let Some(previous) = row.profile_observed_at
    {
        row.profile_company_history.push(CompanyObservation {
            company: row.profile_company.clone(),
            observed_at: Some(previous),
            last_observed_at: Some(previous),
        });
    }
    let company = profile.company.as_deref().unwrap_or("").trim().to_string();
    // Keep runs of identical values: extend the last run or start a new one.
    match row.profile_company_history.last_mut() {
        Some(last) if last.company == company => last.last_observed_at = Some(observed_at),
        _ => row.profile_company_history.push(CompanyObservation {
            company: company.clone(),
            observed_at: Some(observed_at),
            last_observed_at: Some(observed_at),
        }),
    }
    row.profile_company = company;
    if let Some(organizations) = &profile.organizations {
        let mut organizations: Vec<String> = organizations.iter().map(|o| o.to_lowercase()).collect();
        organizations.sort();
        organizations.dedup();
        match row.organization_history.last_mut() {
            Some(last) if last.organizations == organizations => last.last_observed_at = Some(observed_at),
            _ => row.organization_history.push(OrganizationObservation {
                organizations: organizations.clone(),
                observed_at: Some(observed_at),
                last_observed_at: Some(observed_at),
            }),
        }
        row.organizations = organizations;
    }
    row.profile_observed_at = Some(observed_at);
    row.profile_checked_at = None;
    row.profile_name_checked = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_normalized_emails() {
        assert_eq!(email_hash(" Ada@Example.COM "), email_hash("ada@example.com"));
        assert_eq!(email_hash("ada@example.com").len(), 32);
        assert_eq!(email_hash("  "), "");
    }

    #[test]
    fn parses_noreply_addresses() {
        assert_eq!(
            parse_noreply("49699333+dependabot[bot]@users.noreply.github.com"),
            Some(Noreply::WithId { id: "49699333".into(), login: "dependabot[bot]".into() })
        );
        assert_eq!(
            parse_noreply("octocat@users.noreply.github.com"),
            Some(Noreply::LoginOnly { login: "octocat".into() })
        );
        assert_eq!(parse_noreply("noreply@github.com"), None);
        assert_eq!(parse_noreply("ada@example.com"), None);
    }

    fn row(login: &str, display: &str, company: &str) -> Contributor {
        Contributor {
            id: "github:1".into(),
            login: login.into(),
            display_name: display.into(),
            profile_company: company.into(),
            identity_kind: "HUMAN".into(),
            identity_kind_source: "GITHUB_ACCOUNT_TYPE".into(),
            profile_name_checked: true,
            ..Contributor::default()
        }
    }

    #[test]
    fn merge_keeps_enriched_name_and_company() {
        let old = row("ada", "Ada Lovelace", "Analytical Engines");
        let update = Contributor { profile_name_checked: false, ..row("ada", "ada", "") };
        let merged = merge_contributor(Some(&old), update);
        assert_eq!(merged.display_name, "Ada Lovelace");
        assert_eq!(merged.profile_company, "Analytical Engines");
        assert!(merged.profile_name_checked);

        let renamed = merge_contributor(Some(&old), row("ada2", "Ada L.", "Other"));
        assert_eq!(renamed.login, "ada2");
        assert_eq!(renamed.display_name, "Ada L.");
        assert_eq!(renamed.profile_company, "Analytical Engines");

        // Heuristic bot classification is not reverted by a later GitHub User payload.
        let mut bot = row("helper-bot", "helper-bot", "");
        bot.identity_kind = "BOT".into();
        bot.identity_kind_source = "BOT_NAME_HEURISTIC".into();
        bot.is_bot = true;
        let synced = merge_contributor(Some(&bot), row("helper-bot", "Helper Bot", ""));
        assert_eq!(synced.identity_kind, "BOT");
        assert_eq!(synced.identity_kind_source, "BOT_NAME_HEURISTIC");
        assert!(synced.is_bot);

        // Removing a catalog rule allows a subsequent GitHub User payload to restore HUMAN.
        let mut former_rule_bot = row("former-bot", "Former Bot", "");
        former_rule_bot.identity_kind = "BOT".into();
        former_rule_bot.identity_kind_source = "CATALOG_RULE".into();
        former_rule_bot.is_bot = true;
        let restored = merge_contributor(Some(&former_rule_bot), row("former-bot", "Former Bot", ""));
        assert_eq!(restored.identity_kind, "HUMAN");
        assert_eq!(restored.identity_kind_source, "GITHUB_ACCOUNT_TYPE");
        assert!(!restored.is_bot);

        // A failed lookup recorded in profile_checked_at does not fabricate an empty
        // company observation when the profile is later fetched successfully.
        let mut unchecked = row("old-login", "Old", "");
        unchecked.profile_observed_at = None;
        unchecked.profile_name_checked = false;
        unchecked.profile_checked_at = Some(Ts(1_700_000_000));
        let mut renamed_back = merge_contributor(Some(&unchecked), row("new-login", "New", ""));
        assert_eq!(renamed_back.profile_checked_at, None);
        apply_profile(
            &mut renamed_back,
            &Account {
                database_id: 1,
                login: "new-login".into(),
                name: Some("New".into()),
                company: Some("Acme".into()),
                ..Account::default()
            },
            Ts(1_700_100_000),
        );
        assert_eq!(renamed_back.profile_company_history.len(), 1);
        assert_eq!(renamed_back.profile_company_history[0].company, "Acme");

        // Malformed email domains are rejected; IDN punycode TLDs are preserved.
        assert_eq!(corporate_domain("a@1.2"), "");
        assert_eq!(corporate_domain("a@foo: bar.com"), "");
        assert_eq!(corporate_domain("a@-bad.com"), "");
        assert_eq!(corporate_domain("a@corp.xn--p1ai"), "corp.xn--p1ai");
    }

    #[test]
    fn profile_refresh_records_company_history() {
        let mut contributor = row("ada", "ada", "Old Co");
        contributor.profile_observed_at = Some(Ts(100));
        let profile = Account {
            database_id: 1,
            login: "ada".into(),
            account_type: "User".into(),
            name: Some("Ada".into()),
            company: None,
            url: Some("https://github.com/ada".into()),
            organizations: Some(vec!["FlyteOrg".into()]),
        };
        apply_profile(&mut contributor, &profile, Ts(200));
        assert_eq!(contributor.display_name, "Ada");
        assert_eq!(contributor.profile_company, "");
        let history: Vec<_> =
            contributor.profile_company_history.iter().map(|o| (o.company.as_str(), o.observed_at)).collect();
        assert_eq!(history, vec![("Old Co", Some(Ts(100))), ("", Some(Ts(200)))]);
        assert_eq!(contributor.organizations, vec!["flyteorg"]);
        // An unchanged value extends the last run instead of adding an observation.
        apply_profile(&mut contributor, &profile, Ts(300));
        assert_eq!(contributor.profile_company_history.len(), 2);
        assert_eq!(contributor.profile_company_history[1].last_observed_at, Some(Ts(300)));
        assert_eq!(contributor.organization_history.len(), 1);
        assert_eq!(contributor.organization_history[0].last_observed_at, Some(Ts(300)));
    }

    #[test]
    fn corporate_domains_only() {
        assert_eq!(corporate_domain("Jane.Doe@Union.ai"), "union.ai");
        assert_eq!(corporate_domain("jane@gmail.com"), "");
        assert_eq!(corporate_domain("jane@yahoo.co.uk"), "");
        assert_eq!(corporate_domain("1+jane@users.noreply.github.com"), "");
        assert_eq!(corporate_domain("noreply@anthropic.com"), "");
        assert_eq!(corporate_domain("root@localhost"), "");
        assert_eq!(corporate_domain("not-an-email"), "");
        assert_eq!(corporate_domain("jane@alumni.bits-pilani.ac.in"), "");
        assert_eq!(corporate_domain("jane@example.com"), "");
    }
}
