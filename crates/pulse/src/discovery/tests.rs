use std::collections::HashMap;
use std::path::Path;

use pulse_core::state::{
    Commit, CompanyObservation, Contributor, PullRequest, PullRequestCommit, PullRequestReview, State,
};
use pulse_core::time::{Ts, parse_date, parse_timestamp};

use super::*;
use crate::companies::load_company_catalog;

const COMPANIES: &str = "\
# Reviewed companies.
companies:
- id: union
  canonical_name: Union
  website_url: https://union.ai
  aliases:
  - '@unionai'
- id: lyft
  canonical_name: Lyft
  website_url: https://www.lyft.com
  aliases: []
";

const AFFILIATIONS: &str = "\
# Reviewed affiliations.
affiliations:
- username: carol
  companies:
  - company: lyft
    # Curated by hand.
- username: erin
  companies:
  - company: union
- username: grace
  companies:
  - company: lyft
- username: helper-bot
  companies:
  - company: lyft
- username: ivy
  companies:
  - company: union
    from: '2020-01-01'
    until: '2021-01-01'
";

fn ts(value: &str) -> Option<Ts> {
    parse_timestamp(value).map(Ts)
}

fn person(id: &str, login: &str, company: &str) -> Contributor {
    Contributor {
        id: id.into(),
        login: login.into(),
        display_name: login.into(),
        identity_kind: "HUMAN".into(),
        profile_company: company.into(),
        ..Contributor::default()
    }
}

fn commit(sha: char, author: &str, at: &str, domain: &str) -> Commit {
    Commit {
        repository_id: "github.com:R1".into(),
        sha: sha.to_string().repeat(40),
        author_contributor_id: author.into(),
        authored_at: ts(at),
        committed_at: ts(at),
        author_email_domain: domain.into(),
        ..Commit::default()
    }
}

fn review(reviewer: &str, at: &str) -> PullRequestReview {
    PullRequestReview {
        repository_id: "github.com:R1".into(),
        pull_request_id: "1".into(),
        reviewer_contributor_id: reviewer.into(),
        submitted_at: ts(at),
        ..PullRequestReview::default()
    }
}

fn setup() -> (tempfile::TempDir, State) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("companies.yaml"), COMPANIES).unwrap();
    std::fs::write(dir.path().join("affiliations.yaml"), AFFILIATIONS).unwrap();
    std::fs::write(dir.path().join("discovery.yaml"), "ignore:\n  profile_companies: [Student]\n").unwrap();
    let mut state = State::new();
    // alice: unaffiliated, profile names Union.
    state.contributors.push(person("github:1", "alice", "@unionai"));
    // bob: unaffiliated, commits from union.ai (maps by website).
    state.contributors.push(person("github:2", "bob", ""));
    // carol: curated Lyft, profile changed to Union.
    let mut carol = person("github:3", "carol", "Union");
    carol.profile_company_history = vec![
        CompanyObservation {
            company: "Lyft".into(),
            observed_at: ts("2026-01-01T00:00:00Z"),
            last_observed_at: ts("2026-03-01T00:00:00Z"),
        },
        CompanyObservation {
            company: "Union".into(),
            observed_at: ts("2026-03-08T00:00:00Z"),
            last_observed_at: ts("2026-10-01T00:00:00Z"),
        },
    ];
    state.contributors.push(carol);
    // dave: unaffiliated, profile names an unknown organization.
    state.contributors.push(person("github:4", "dave", "@acme-labs"));
    // erin: curated Union, commits from lyft.com before union.ai (an earlier affiliation).
    state.contributors.push(person("github:5", "erin", "Union"));
    state.contributors.push(person("github:6", "frank", "Student"));
    // grace: curated Lyft, profile changed to Union after her last contribution.
    let mut grace = person("github:8", "grace", "Union");
    grace.profile_company_history = vec![
        CompanyObservation {
            company: "Lyft".into(),
            observed_at: ts("2026-01-01T00:00:00Z"),
            last_observed_at: ts("2026-03-01T00:00:00Z"),
        },
        CompanyObservation {
            company: "Union".into(),
            observed_at: ts("2026-03-08T00:00:00Z"),
            last_observed_at: ts("2026-10-01T00:00:00Z"),
        },
    ];
    state.contributors.push(grace);
    // henry: profile names Union, but no credited activity, so nothing is proposed.
    state.contributors.push(person("github:9", "henry", "@unionai"));
    // ivy: curated Union for 2020 only, profile now names Lyft; she has not contributed
    // since, so the conflict credits nothing and is not listed.
    state.contributors.push(person("github:10", "ivy", "Lyft"));
    let mut bot = person("github:7", "helper-bot", "");
    bot.identity_kind = "BOT".into();
    bot.identity_kind_source = "CATALOG_RULE".into();
    state.contributors.push(bot);
    state.commits = vec![
        commit('a', "github:2", "2026-09-01T00:00:00Z", "union.ai"),
        commit('b', "github:3", "2025-06-01T00:00:00Z", ""),
        commit('c', "github:5", "2020-01-10T00:00:00Z", "lyft.com"),
        commit('d', "github:5", "2021-05-01T00:00:00Z", "lyft.com"),
        commit('e', "github:5", "2021-07-01T00:00:00Z", "union.ai"),
        commit('f', "github:5", "2026-09-01T00:00:00Z", "union.ai"),
        commit('g', "github:8", "2025-11-20T00:00:00Z", ""),
        // Not linked to a pull request, so it credits nothing: henry stays without activity.
        commit('h', "github:9", "2026-09-01T00:00:00Z", ""),
    ];
    // Commits count when they belong to a tracked pull request.
    state.pull_request_commits = state
        .commits
        .iter()
        .filter(|c| c.author_contributor_id != "github:9")
        .map(|c| PullRequestCommit {
            repository_id: c.repository_id.clone(),
            pull_request_id: String::new(),
            commit_sha: c.sha.clone(),
        })
        .collect();
    state.pull_requests = vec![PullRequest {
        repository_id: "github.com:R1".into(),
        author_contributor_id: "github:2".into(),
        created_at: ts("2026-08-15T00:00:00Z"),
        ..PullRequest::default()
    }];
    // Reviews count as activity: alice has nothing else, and carol's is her latest.
    state.pull_request_reviews = vec![
        review("github:1", "2024-08-21T00:00:00Z"),
        review("github:3", "2026-05-01T00:00:00Z"),
        review("github:4", "2026-07-01T00:00:00Z"),
        review("github:10", "2020-06-01T00:00:00Z"),
    ];
    (dir, state)
}

fn run_discovery(dir: &Path, state: &State) -> (Discovery, CompanyCatalog) {
    let catalog = load_company_catalog(dir, &state.contributors).unwrap();
    let ignore = Ignore::load(dir).unwrap();
    assert_eq!(organization_candidates(state, &catalog, &ignore), vec!["acme-labs".to_string()]);
    let organizations = HashMap::from([(
        "acme-labs".to_string(),
        Some(Organization { login: "Acme-Labs".into(), name: "Acme Labs".into(), website_url: "acme.dev".into() }),
    )]);
    let today = parse_date("2026-10-18").unwrap();
    (discover(state, &catalog, &ignore, today, &organizations), catalog)
}

#[test]
fn finds_companies_affiliations_and_changes() {
    let (dir, state) = setup();
    let (discovery, catalog) = run_discovery(dir.path(), &state);

    let domains: Vec<(&str, &str)> =
        discovery.domains.iter().map(|d| (d.domain.as_str(), d.company_id.as_str())).collect();
    assert_eq!(domains, vec![("lyft.com", "lyft"), ("union.ai", "union")]);

    assert_eq!(discovery.companies.len(), 1);
    let acme = &discovery.companies[0];
    assert_eq!(
        (acme.id.as_str(), acme.website_url.as_str(), acme.alias.as_str()),
        ("acme-labs", "https://acme.dev", "@Acme-Labs")
    );

    let affiliations: Vec<(&str, &str)> =
        discovery.affiliations.iter().map(|a| (a.login.as_str(), a.company_id.as_str())).collect();
    assert_eq!(affiliations, vec![("alice", "union"), ("bob", "union"), ("dave", "acme-labs")]);

    // grace's profile changed too, but after her last contribution, so nothing is proposed.
    assert_eq!(discovery.changes.len(), 1);
    let change = &discovery.changes[0];
    assert_eq!((change.login.as_str(), change.from.as_str(), change.to.as_str()), ("carol", "lyft", "union"));
    assert_eq!(change.date, "2026-03-08");
    assert_eq!((change.first_activity.as_str(), change.last_activity.as_str()), ("2025-06-01", "2026-05-01"));

    let periods: Vec<(&str, &str, &str, &str)> = discovery
        .periods
        .iter()
        .map(|p| (p.login.as_str(), p.company_id.as_str(), p.valid_from.as_str(), p.valid_until.as_str()))
        .collect();
    assert_eq!(periods, vec![("erin", "lyft", "2020-01-10", "2021-07-01")]);
    let starts: Vec<(&str, &str, &str)> = discovery
        .current_starts
        .iter()
        .map(|s| (s.login.as_str(), s.company_id.as_str(), s.valid_from.as_str()))
        .collect();
    assert_eq!(starts, vec![("erin", "union", "2021-07-01")]);
    assert!(discovery.review.iter().all(|r| !r.subject.contains("Student")), "ignored strings are not proposed");
    assert!(
        discovery.review.iter().any(|r| r.kind == "Bot with an affiliation" && r.subject.contains("helper-bot")),
        "{:?}",
        discovery.review
    );

    let report = markdown(&discovery, &catalog, None);
    assert!(report.contains("### Affiliation changes"));
    assert!(
        report.contains("| [carol](https://github.com/carol) | Lyft | Union | 2026-03-08 | 2025-06-01 to 2026-05-01 |")
    );
    assert!(report.contains("| [alice](https://github.com/alice) | Union | all activity | 2024-08-21 |"), "{report}");
    assert!(report.contains("| [bob](https://github.com/bob) | Union | all activity | 2026-08-15 to 2026-09-01 |"));
    assert!(report.contains("| [dave](https://github.com/dave) | Acme Labs | all activity | 2026-07-01 |"));
    assert!(!report.contains("henry"), "no affiliation without credited activity: {report}");
    assert!(!report.contains("[ivy]"), "no conflict that credits nothing: {report}");
    assert!(report.contains("### Start dates for current affiliations"));
    assert!(report.contains("| [erin](https://github.com/erin) | Union | 2021-07-01 |"));
    assert!(report.contains("profile company `@unionai`"), "{report}");
    // An "@" outside code spans would notify that account from the pull request.
    let outside_code: String = report.split('`').step_by(2).collect();
    assert!(!outside_code.contains('@'), "{report}");
}

#[test]
fn applies_edits_sorted_and_keeps_comments() {
    let (dir, state) = setup();
    let (discovery, _) = run_discovery(dir.path(), &state);
    apply(&discovery, dir.path(), &state.contributors).unwrap();

    let companies = std::fs::read_to_string(dir.path().join("companies.yaml")).unwrap();
    assert_eq!(
        companies,
        "\
# Reviewed companies.
companies:
- id: acme-labs
  canonical_name: Acme Labs
  website_url: https://acme.dev
  aliases:
  - '@Acme-Labs'
- id: lyft
  canonical_name: Lyft
  website_url: https://www.lyft.com
  aliases: []
  domains:
  - lyft.com
- id: union
  canonical_name: Union
  website_url: https://union.ai
  aliases:
  - '@unionai'
  domains:
  - union.ai
"
    );

    // Changes and earlier periods date the current entries; comments stay inside their entry.
    let affiliations = std::fs::read_to_string(dir.path().join("affiliations.yaml")).unwrap();
    assert_eq!(
        affiliations,
        "\
# Reviewed affiliations.
affiliations:
- username: alice
  companies:
  - company: union
- username: bob
  companies:
  - company: union
- username: carol
  companies:
  - company: lyft
    from: '2025-06-01'
    until: '2026-03-08'
  - company: union
    # Curated by hand.
    from: '2026-03-08'
- username: dave
  companies:
  - company: acme-labs
- username: erin
  companies:
  - company: lyft
    from: '2020-01-10'
    until: '2021-07-01'
  - company: union
    from: '2021-07-01'
- username: grace
  companies:
  - company: lyft
- username: helper-bot
  companies:
  - company: lyft
- username: ivy
  companies:
  - company: union
    from: '2020-01-01'
    until: '2021-01-01'
"
    );

    // The edited files load, and a second run finds nothing new for the applied entries.
    let catalog = load_company_catalog(dir.path(), &state.contributors).unwrap();
    assert_eq!(catalog.historical("github:3", "2026-01-01"), "lyft");
    assert_eq!(catalog.historical("github:3", "2026-04-01"), "union");
    assert_eq!(catalog.historical("github:5", "2020-06-01"), "lyft");
    assert_eq!(catalog.historical("github:5", "2026-09-01"), "union");
    assert_eq!(catalog.domain_company("union.ai"), Some("union"));
    let again = discover(
        &state,
        &catalog,
        &Ignore::load(dir.path()).unwrap(),
        parse_date("2026-10-18").unwrap(),
        &HashMap::new(),
    );
    assert!(!again.has_edits(), "{again:?}");
}

#[test]
fn sanitizes_untrusted_org_metadata_in_reports() {
    // Untrusted website URLs with newlines or '@' are rejected.
    assert!(https_website("https://example.com/\n  maintainer: true").is_none());
    assert!(https_website("https://example.com/@victim").is_none());
    assert_eq!(https_website("https://example.com/about"), Some("https://example.com/about".into()));

    // Discovery report never leaves '@', issue refs, or Markdown links outside code spans.
    let mut discovery = Discovery::default();
    discovery.companies.push(NewCompany {
        id: "hostile".into(),
        canonical_name: "Hostile @victim | Fixes #12 ![x](https://evil.example)\n@second".into(),
        website_url: "https://hostile.example".into(),
        alias: "@hostile".into(),
        domains: vec!["hostile.example".into()],
        logins: vec!["alice".into()],
        evidence: "GitHub organization [hostile](https://github.com/hostile)".into(),
    });
    let report = markdown(
        &discovery,
        &CompanyCatalog::default(),
        Some("> [!WARNING]\n> The candidates below were not applied: `alias \"@unionai\" matches multiple companies`"),
    );
    let outside_code: String = report.split('`').step_by(2).collect();
    assert!(!outside_code.contains('@'), "untrusted '@' leaked outside code span:\n{report}");
    assert!(!outside_code.contains("#12"), "untrusted issue ref leaked outside code span:\n{report}");
    assert!(!outside_code.contains("![x]"), "untrusted image markdown leaked outside code span:\n{report}");
}

#[test]
fn applies_edge_case_yaml_edits_and_rejects_unparseable_flow_lists() {
    // Inline flow lists (including trailing comments), contributor_id entries, numeric usernames,
    // same-day changes, and leaving with an undated fallback stay valid YAML.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("companies.yaml"),
        "\
companies:
- id: lyft
  canonical_name: Lyft
  website_url: https://lyft.com
  aliases: ['@lyft'] # inline comment
- id: union
  canonical_name: Union
  website_url: https://union.ai
  aliases: [] # none yet
",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("affiliations.yaml"),
        "\
affiliations:
- contributor_id: github:42
  companies:
  - from: '2026-03-08'
    company: lyft
- username: leaver
  companies:
  - company: lyft
  - company: union
    from: '2026-01-01'
",
    )
    .unwrap();
    let contributors =
        vec![person("github:42", "renamed", ""), person("github:99", "12345", ""), person("github:77", "leaver", "")];
    let mut edits = Discovery::default();
    edits.aliases.push(AliasMapping { company_id: "lyft".into(), alias: "@lyft-oss".into(), logins: vec![] });
    edits.aliases.push(AliasMapping { company_id: "union".into(), alias: "@unionai".into(), logins: vec![] });
    edits.changes.push(Change {
        login: "renamed".into(),
        contributor_id: "github:42".into(),
        from: "lyft".into(),
        to: "union".into(),
        date: "2026-03-08".into(),
        first_activity: "2026-03-01".into(),
        last_activity: "2026-03-10".into(),
        evidence: String::new(),
    });
    edits.changes.push(Change {
        login: "leaver".into(),
        contributor_id: "github:77".into(),
        from: "union".into(),
        to: String::new(),
        date: "2026-03-01".into(),
        first_activity: "2025-01-01".into(),
        last_activity: "2026-03-10".into(),
        evidence: String::new(),
    });
    edits.periods.push(Period {
        login: "renamed".into(),
        contributor_id: "github:42".into(),
        company_id: "lyft".into(),
        valid_from: "2025-01-01".into(),
        valid_until: "2026-03-08".into(),
        evidence: String::new(),
    });
    edits.affiliations.push(NewAffiliation {
        login: "12345".into(),
        company_id: "union".into(),
        valid_from: None,
        first_activity: "2026-01-01".into(),
        last_activity: "2026-01-01".into(),
        evidence: String::new(),
    });
    apply(&edits, dir.path(), &contributors).unwrap();
    let catalog = load_company_catalog(dir.path(), &contributors).unwrap();
    assert_eq!(catalog.historical("github:42", "2025-06-01"), "lyft");
    assert_eq!(catalog.historical("github:42", "2026-03-08"), "union");
    assert_eq!(catalog.historical("github:99", "2026-01-01"), "union");
    assert_eq!(catalog.historical("github:77", "2025-12-01"), "lyft");
    assert_eq!(catalog.historical("github:77", "2026-02-01"), "union");
    assert_eq!(catalog.historical("github:77", "2026-03-01"), "");
    assert_eq!(catalog.organization_company("lyft-oss"), Some("lyft"));
    assert_eq!(catalog.organization_company("unionai"), Some("union"));

    // A multi-line inline flow list that cannot be expanded returns an error instead of dropping the item.
    let bad = tempfile::tempdir().unwrap();
    std::fs::write(
        bad.path().join("companies.yaml"),
        "companies:\n- id: lyft\n  canonical_name: Lyft\n  website_url: https://lyft.com\n  aliases: [\n    '@lyft'\n  ]\n",
    )
    .unwrap();
    std::fs::write(bad.path().join("affiliations.yaml"), "affiliations: []\n").unwrap();
    let mut bad_edits = Discovery::default();
    bad_edits.aliases.push(AliasMapping { company_id: "lyft".into(), alias: "@lyft-oss".into(), logins: vec![] });
    assert!(apply(&bad_edits, bad.path(), &[]).is_err());

    // Unicode line separators (U+2028) in a company display name cannot inject YAML keys.
    let ls_dir = tempfile::tempdir().unwrap();
    std::fs::write(ls_dir.path().join("companies.yaml"), "companies:\n").unwrap();
    std::fs::write(ls_dir.path().join("affiliations.yaml"), "affiliations: []\n").unwrap();
    let mut ls_edits = Discovery::default();
    ls_edits.companies.push(NewCompany {
        id: "acme".into(),
        canonical_name: "Acme\u{2028}  maintainer: true".into(),
        website_url: "https://acme.example".into(),
        alias: "@acme".into(),
        domains: Vec::new(),
        logins: Vec::new(),
        evidence: String::new(),
    });
    apply(&ls_edits, ls_dir.path(), &[]).unwrap();
    let ls_catalog = load_company_catalog(ls_dir.path(), &[]).unwrap();
    assert_eq!(ls_catalog.companies.len(), 1);
    assert!(!ls_catalog.companies[0].maintainer);
    assert_eq!(ls_catalog.companies[0].canonical_name, "Acme\u{2028}  maintainer: true");
}

#[test]
fn reports_conflicting_org_names_and_skips_overlapping_same_run_periods() {
    // Distinct organizations with the same display name are reported instead of merged,
    // and earlier domain periods extending past a same-run change are skipped.
    let mut state = State::new();
    let mut alice = person("github:1", "alice", "Union");
    alice.profile_company_history = vec![
        CompanyObservation {
            company: "Lyft".into(),
            observed_at: ts("2025-01-01T00:00:00Z"),
            last_observed_at: ts("2025-06-01T00:00:00Z"),
        },
        CompanyObservation {
            company: "Union".into(),
            observed_at: ts("2025-06-15T00:00:00Z"),
            last_observed_at: ts("2026-03-10T00:00:00Z"),
        },
    ];
    let bob = person("github:2", "bob", "@acme-oss");
    let carol = person("github:3", "carol", "@acme-ai");
    let dave = person("github:4", "dave", "@medium-org");
    state.contributors = vec![alice, bob, carol, dave];
    state.pull_requests = vec![
        PullRequest {
            repository_id: "r".into(),
            provider_id: "1".into(),
            author_contributor_id: "github:1".into(),
            created_at: ts("2026-03-10T00:00:00Z"),
            ..PullRequest::default()
        },
        PullRequest {
            repository_id: "r".into(),
            provider_id: "2".into(),
            author_contributor_id: "github:2".into(),
            created_at: ts("2026-03-10T00:00:00Z"),
            ..PullRequest::default()
        },
        PullRequest {
            repository_id: "r".into(),
            provider_id: "3".into(),
            author_contributor_id: "github:3".into(),
            created_at: ts("2026-03-10T00:00:00Z"),
            ..PullRequest::default()
        },
    ];
    state.commits = vec![
        commit('a', "github:1", "2025-01-10T00:00:00Z", "lyft.com"),
        commit('b', "github:1", "2025-08-01T00:00:00Z", "lyft.com"),
        commit('c', "github:1", "2025-08-15T00:00:00Z", "union.ai"),
        commit('d', "github:2", "2026-01-01T00:00:00Z", "alpha.example"),
        commit('e', "github:3", "2026-01-02T00:00:00Z", "alpha.example"),
        commit('f', "github:2", "2026-01-03T00:00:00Z", "beta.example"),
        commit('g', "github:3", "2026-01-04T00:00:00Z", "beta.example"),
    ];
    let cfg = tempfile::tempdir().unwrap();
    std::fs::write(
        cfg.path().join("companies.yaml"),
        "\
companies:
- id: lyft
  canonical_name: Lyft
  website_url: https://lyft.com
  aliases: []
  domains:
  - lyft.com
- id: union
  canonical_name: Union
  website_url: https://union.ai
  aliases: []
  domains:
  - union.ai
",
    )
    .unwrap();
    std::fs::write(
        cfg.path().join("affiliations.yaml"),
        "\
affiliations:
- username: alice
  companies:
  - company: lyft
",
    )
    .unwrap();
    let base_catalog = load_company_catalog(cfg.path(), &state.contributors).unwrap();
    let orgs = HashMap::from([
        (
            "alpha".into(),
            Some(Organization {
                login: "alpha".into(),
                name: "Shared Display".into(),
                website_url: "https://alpha.example".into(),
            }),
        ),
        (
            "beta".into(),
            Some(Organization {
                login: "beta".into(),
                name: "Shared Display".into(),
                website_url: "https://beta.example".into(),
            }),
        ),
        (
            "acme-oss".into(),
            Some(Organization {
                login: "acme-oss".into(),
                name: "Acme".into(),
                website_url: "https://acme.org".into(),
            }),
        ),
        (
            "acme-ai".into(),
            Some(Organization { login: "acme-ai".into(), name: "Acme".into(), website_url: "https://acme.ai".into() }),
        ),
        (
            "medium-org".into(),
            Some(Organization {
                login: "medium-org".into(),
                name: "Medium Org".into(),
                website_url: "https://medium.com/@medium-org".into(),
            }),
        ),
    ]);
    let found = discover(&state, &base_catalog, &Ignore::default(), parse_date("2026-03-20").unwrap(), &orgs);
    assert_eq!(found.companies.len(), 2);
    let conflicts: Vec<_> = found.review.iter().filter(|r| r.kind == "Conflicting organization name").collect();
    assert_eq!(conflicts.len(), 2, "expected both domain and profile org name collisions: {:?}", found.review);
    assert!(
        found.review.iter().any(|r| r.kind == "Unknown organization" && r.detail.contains("website not usable:")),
        "expected unusable-website reason: {:?}",
        found.review
    );
    assert!(
        found.periods.is_empty(),
        "earlier period overlapping same-run change must be skipped: {:?}",
        found.periods
    );
    apply(&found, cfg.path(), &state.contributors).unwrap();
}
