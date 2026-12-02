//! End to end: a small state → snapshot → every dashboard route.

use std::path::Path;

use pulse::companies::load_company_catalog;
use pulse::snapshot_builder::build_snapshot;
use pulse_core::snapshot::Snapshot;
use pulse_core::state::{
    Commit, Contributor, Language, PullRequest, PullRequestCommit, PullRequestReview, Repository, State, TargetBranch,
};
use pulse_core::time::{Ts, day_of, parse_timestamp};
use pulse_core::views::Dataset;
use serde_json::Value;

fn ts(value: &str) -> Option<Ts> {
    parse_timestamp(value).map(Ts)
}

fn person(id: &str, login: &str, name: &str, kind: &str) -> Contributor {
    Contributor {
        id: id.into(),
        provider: "GITHUB".into(),
        login: login.into(),
        display_name: name.into(),
        identity_kind: kind.into(),
        identity_kind_source: "GITHUB_ACCOUNT_TYPE".into(),
        ..Contributor::default()
    }
}

fn state() -> State {
    let mut state = State::new();
    state.generated_at = ts("2026-10-10T00:00:00Z");
    state.repositories = vec![
        Repository {
            repository_id: "github.com:R1".into(),
            owner: "flyteorg".into(),
            name: "flyte".into(),
            module: "core".into(),
            status: "ACTIVE".into(),
            target_branches: vec![
                TargetBranch { name: "main".into(), label: "v2".into() },
                TargetBranch { name: "master".into(), label: "v1".into() },
            ],
            languages: vec![
                Language { name: "Go".into(), color: "#00ADD8".into(), bytes: 750 },
                Language { name: "Python".into(), color: "#3572A5".into(), bytes: 250 },
            ],
            ..Repository::default()
        },
        Repository {
            repository_id: "github.com:R2".into(),
            owner: "flyteorg".into(),
            name: "flytekit".into(),
            status: "ACTIVE".into(),
            target_branches: vec![TargetBranch { name: "master".into(), label: "v1".into() }],
            languages: vec![Language { name: "Python".into(), color: "#3572A5".into(), bytes: 1000 }],
            ..Repository::default()
        },
    ];
    state.contributors = vec![
        person("github:1", "alice", "Alice", "HUMAN"),
        person("github:2", "bob", "Bob", "HUMAN"),
        person("github:3", "dependabot[bot]", "dependabot[bot]", "BOT"),
    ];
    let pr = |repo: &str, id: &str, number: u64, author: &str, branch: &str, created: &str, merged: Option<&str>| {
        PullRequest {
            repository_id: repo.into(),
            provider_id: id.into(),
            number,
            author_contributor_id: author.into(),
            title: format!("PR {number}"),
            state: if merged.is_some() { "merged" } else { "open" }.into(),
            created_at: ts(created),
            merged_at: merged.and_then(ts),
            target_branch: branch.into(),
            additions: 10,
            deletions: 2,
            commit_count: 1,
            ..PullRequest::default()
        }
    };
    state.pull_requests = vec![
        pr("github.com:R1", "100", 1, "github:1", "main", "2026-10-01T10:00:00Z", Some("2026-10-02T10:00:00Z")),
        pr("github.com:R1", "101", 2, "github:2", "master", "2026-10-03T10:00:00Z", None),
        pr("github.com:R2", "200", 3, "github:3", "master", "2026-10-04T10:00:00Z", Some("2026-10-05T10:00:00Z")),
    ];
    let commit = |repo: &str, sha: char, author: &str, at: &str, message: &str| Commit {
        repository_id: repo.into(),
        sha: sha.to_string().repeat(40),
        author_contributor_id: author.into(),
        committer_contributor_id: author.into(),
        author_name: "Git Name".into(),
        committed_at: ts(at),
        message: message.into(),
        ..Commit::default()
    };
    state.commits = vec![
        commit(
            "github.com:R1",
            'a',
            "github:1",
            "2026-10-01T11:00:00Z",
            "Add feature\n\nCo-authored-by: Bob <2+bob@users.noreply.github.com>\nCo-Authored-By: Claude Opus 4.5 <noreply@anthropic.com>",
        ),
        commit("github.com:R1", 'b', "github:2", "2026-10-03T11:00:00Z", "Fix\n\nAssisted-By: Cursor"),
        commit("github.com:R2", 'c', "github:3", "2026-10-04T11:00:00Z", "Bump deps"),
        // On a branch but not linked to a pull request: stored, not counted.
        commit("github.com:R2", 'd', "github:1", "2026-10-04T12:00:00Z", "Direct push"),
    ];
    let link = |repo: &str, pr: &str, sha: char| PullRequestCommit {
        repository_id: repo.into(),
        pull_request_id: pr.into(),
        commit_sha: sha.to_string().repeat(40),
    };
    state.pull_request_commits =
        vec![link("github.com:R1", "100", 'a'), link("github.com:R1", "101", 'b'), link("github.com:R2", "200", 'c')];
    let review = |repo: &str, pr: &str, id: &str, reviewer: &str, at: &str| PullRequestReview {
        repository_id: repo.into(),
        pull_request_id: pr.into(),
        provider_id: id.into(),
        reviewer_contributor_id: reviewer.into(),
        state: "COMMENTED".into(),
        submitted_at: ts(at),
    };
    state.pull_request_reviews = vec![
        // PR 1 (opened 10:00, merged the next day): bob's first review six hours later
        // counts once; the author's own reply and the bot's review do not count.
        review("github.com:R1", "100", "1", "github:3", "2026-10-01T11:00:00Z"),
        review("github.com:R1", "100", "2", "github:1", "2026-10-01T12:00:00Z"),
        review("github.com:R1", "100", "3", "github:2", "2026-10-01T16:00:00Z"),
        review("github.com:R1", "100", "4", "github:2", "2026-10-01T18:00:00Z"),
        // Alice reviews an open PR and the bot's PR; neither counts toward coverage.
        review("github.com:R1", "101", "5", "github:1", "2026-10-03T12:00:00Z"),
        review("github.com:R2", "200", "6", "github:1", "2026-10-05T09:00:00Z"),
    ];
    state
}

fn dataset() -> Dataset {
    dataset_of(state())
}

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn dataset_of(state: State) -> Dataset {
    dataset_with_config(state, &fixtures())
}

fn dataset_with_config(state: State, config: &Path) -> Dataset {
    let companies = load_company_catalog(config, &state.contributors).unwrap();
    let snapshot = build_snapshot(&state, &companies, parse_timestamp("2026-10-10T12:00:00Z").unwrap());
    Dataset::new(Snapshot::decode(&snapshot.encode().unwrap()).unwrap())
}

fn today() -> i32 {
    day_of(parse_timestamp("2026-10-10T00:00:00Z").unwrap())
}

fn get(data: &Dataset, url: &str) -> Value {
    data.request(url, today()).unwrap_or_else(|e| panic!("{url}: {e:?}"))
}

#[test]
fn overview_counts_human_activity() {
    let data = dataset();
    let overview = get(&data, "/api/dashboard?days=30");
    let summary = &overview["summary"];
    assert_eq!(summary["pull_requests_opened"], 2, "bot PRs are excluded");
    assert_eq!(summary["pull_requests_merged"], 1);
    assert_eq!(summary["commits"], 2, "bot commits and unlinked commits are excluded");
    assert_eq!(summary["active_human_contributors"], 2);
    // flyte tracks two branches, so it appears once per branch.
    let names: Vec<&str> =
        overview["repository_activity"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"flyteorg/flyte · v2") && names.contains(&"flyteorg/flyte · v1"), "{names:?}");
    let bob = overview["human_top_contributors"].as_array().unwrap().iter().find(|c| c["id"] == "github/bob").unwrap();
    assert_eq!(bob["shared_additions"], 10, "co-authors share the merged PR's lines");
    let ids: Vec<&str> =
        overview["top_contributors"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert!(ids.iter().all(|id| !id.starts_with("ai-")), "AI attribution keys are not contributors: {ids:?}");
    let community: Vec<&str> =
        overview["community_top_contributors"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(community, ["github/bob"], "Alice works at Union, the maintainer company");
    assert_eq!(overview["maintainer_companies"], serde_json::json!(["Union"]));
}

#[test]
fn ai_attribution_from_trailers() {
    let data = dataset();
    let ai = get(&data, "/api/ai-usage");
    assert_eq!(ai["summary"]["commits_with_ai"], 2);
    assert_eq!(ai["summary"]["commits_ai_coauthored"], 1);
    assert_eq!(ai["summary"]["commits_ai_assisted"], 1);
    let providers: Vec<&str> =
        ai["top_ai_providers"].as_array().unwrap().iter().map(|p| p["provider"].as_str().unwrap()).collect();
    assert!(providers.contains(&"Claude") && providers.contains(&"Cursor"), "{providers:?}");
    let claude = get(&data, "/api/ai-contributors/provider%3Aclaude?provider=Claude&days=all");
    assert_eq!(claude["summary"]["commits_ai_coauthored"], 1);
    assert_eq!(claude["summary"]["shared_additions"], 10);
    // Point releases group under the major version; the exact versions are listed.
    assert_eq!(claude["models"][0]["key"], "claude:opus 4");
    assert_eq!(claude["models"][0]["model"], "Opus 4");
    assert_eq!(claude["models"][0]["versions"], serde_json::json!(["4.5"]));
}

#[test]
fn language_breakdowns() {
    let data = dataset();
    let names = |value: &Value| -> Vec<(String, f64)> {
        value["languages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l["name"].as_str().unwrap().to_string(), l["share"].as_f64().unwrap()))
            .collect()
    };
    // Overview sums code size: 750 Go and 1,250 Python bytes.
    let overview = get(&data, "/api/dashboard?days=30");
    assert_eq!(names(&overview), [("Python".to_string(), 0.625), ("Go".to_string(), 0.375)]);
    let repo = get(&data, "/api/repositories/github/flyteorg/flyte?days=365");
    assert_eq!(names(&repo), [("Go".to_string(), 0.75), ("Python".to_string(), 0.25)]);
    assert_eq!(repo["languages"][0]["color"], "#00ADD8");
    // Contributors get the languages of the repositories they committed to.
    let alice = get(&data, "/api/users/github/alice?days=all");
    assert_eq!(names(&alice)[0].0, "Go");
}

#[test]
fn review_metrics() {
    let data = dataset();
    let overview = get(&data, "/api/dashboard?days=30");
    let summary = &overview["summary"];
    assert_eq!(summary["reviews"], 3, "one per reviewer and pull request");
    assert_eq!(summary["active_reviewers"], 2);
    assert_eq!(summary["merged_pull_requests_reviewed"], 1);
    assert_eq!(summary["merged_pull_requests_for_coverage"], 1);
    assert_eq!(summary["review_coverage"], 1.0, "the bot's merged PR is not counted");
    assert_eq!(summary["median_hours_to_first_review"], 6.0);
    assert_eq!(summary["active_human_contributors"], 2, "reviewing alone does not make anyone active");
    let reviewers: Vec<(&str, i64)> = overview["top_reviewers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["login"].as_str().unwrap(), r["reviews"].as_i64().unwrap()))
        .collect();
    assert_eq!(reviewers, [("alice", 2), ("bob", 1)]);

    let repo = get(&data, "/api/repositories/github/flyteorg/flyte?days=365&target_branch=main");
    assert_eq!(repo["summary"]["reviews"], 1);
    assert_eq!(repo["top_reviewers"][0]["login"], "bob");
    let master = get(&data, "/api/repositories/github/flyteorg/flyte?days=365&target_branch=master");
    assert_eq!(master["summary"]["review_coverage"], Value::Null, "no merged PRs");
    assert_eq!(master["summary"]["median_hours_to_first_review"], Value::Null);

    let alice = get(&data, "/api/users/github/alice?days=all");
    assert_eq!(alice["summary"]["reviews"], 2);
    let flytekit = alice["repository_activity"].as_array().unwrap().iter().find(|r| r["name"] == "flyteorg/flytekit");
    assert_eq!(flytekit.unwrap()["reviews"], 1, "repositories she only reviewed are listed");

    let companies = get(&data, "/api/companies?days=all");
    let reviews = |id: &str| {
        companies["companies"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["reviews"].clone()
    };
    assert_eq!(reviews("union"), 2);
    assert_eq!(reviews("independent"), 1);
}

#[test]
fn detail_pages_and_errors() {
    let data = dataset();
    let repo = get(&data, "/api/repositories/github/flyteorg/flyte?days=365&target_branch=main");
    assert_eq!(repo["summary"]["pull_requests_merged"], 1);
    assert_eq!(repo["pull_requests"][0]["url"], "https://github.com/flyteorg/flyte/pull/1");
    let repositories = get(&data, "/api/repositories")["repositories"].clone();
    assert_eq!(repositories.as_array().unwrap().len(), 3);
    // A branch row covers its branch; a repository-wide row covers every tracked branch.
    let branches =
        |name: &str| repositories.as_array().unwrap().iter().find(|r| r["name"] == name).unwrap()["branches"].clone();
    assert_eq!(branches("flyteorg/flyte · v2"), serde_json::json!(["main"]));
    assert_eq!(branches("flyteorg/flytekit"), serde_json::json!(["master"]));

    let users = get(&data, "/api/users");
    assert_eq!(users["users"].as_array().unwrap().len(), 2);
    let alice = get(&data, "/api/users/github/alice/history?days=all");
    assert_eq!(alice["summary"]["commits_authored"], 1);
    assert_eq!(alice["contributor"]["affiliation_history"][0]["company_name"], "Union");
    assert_eq!(alice["ai_usage"]["summary"]["commits_ai_coauthored"], 1);

    let companies = get(&data, "/api/companies?days=all");
    let rows = companies["companies"].as_array().unwrap();
    assert_eq!(rows[0]["id"], "independent", "Bob has no mapping, so his activity is Independent");
    assert_eq!(rows.iter().find(|c| c["id"] == "union").unwrap()["pull_requests_opened"], 1);
    let union = get(&data, "/api/companies/union?days=all");
    assert_eq!(union["summary"]["commits"], 1);
    assert_eq!(union["profile_matches"].as_array().unwrap().len(), 1);

    assert_eq!(data.request("/api/dashboard?days=12", today()).unwrap_err().status, 422);
    assert_eq!(data.request("/api/users/github%3A999", today()).unwrap_err().status, 404);
    assert_eq!(data.request("/api/users/github/nobody", today()).unwrap_err().status, 404);
    assert_eq!(data.request("/api/repositories/github/flyteorg/nope", today()).unwrap_err().status, 404);
    assert_eq!(data.request("/api/companies/nope", today()).unwrap_err().status, 404);
    assert_eq!(data.request("/api/nope", today()).unwrap_err().status, 404);
}

#[test]
fn stale_pull_requests() {
    let mut state = state();
    let open = |number: u64, created: &str, updated: Option<&str>, pr_state: &str| PullRequest {
        repository_id: "github.com:R1".into(),
        provider_id: format!("90{number}"),
        number,
        author_contributor_id: "github:2".into(),
        title: format!("PR {number}"),
        state: pr_state.into(),
        created_at: ts(created),
        updated_at: updated.and_then(ts),
        target_branch: "master".into(),
        ..PullRequest::default()
    };
    state.pull_requests.extend([
        // Quiet for 87 days: stale.
        open(4, "2026-07-01T10:00:00Z", Some("2026-07-15T10:00:00Z"), "open"),
        // Opened long ago but updated recently: not stale.
        open(5, "2026-01-05T10:00:00Z", Some("2026-10-01T10:00:00Z"), "open"),
        // Closed pull requests are never stale.
        open(6, "2026-01-01T10:00:00Z", None, "closed"),
    ]);
    let data = dataset_of(state);

    let listed = |url: &str| {
        let repo = get(&data, url);
        let rows = repo["pull_requests"].as_array().unwrap().clone();
        let numbers: Vec<_> = rows.iter().map(|pr| pr["number"].as_u64().unwrap()).collect();
        let stale: Vec<_> = rows.iter().map(|pr| pr["stale"].as_bool().unwrap()).collect();
        (repo, rows, numbers, stale)
    };
    // Most recently active first; PR 2 has no update time, so its creation counts.
    let (repo, rows, numbers, stale) = listed("/api/repositories/github/flyteorg/flyte?days=365&target_branch=master");
    assert_eq!(repo["stale_after_days"], 60);
    assert_eq!(numbers, [2, 5, 4, 6]);
    assert_eq!(stale, [false, false, true, false]);
    assert_eq!(rows[0]["updated_at"], "2026-10-03T10:00:00+00:00");
    assert_eq!(rows[2]["updated_at"], "2026-07-15T10:00:00+00:00");
    // Open pull requests are listed whatever the range; closed ones only in it.
    let (_, _, numbers, _) = listed("/api/repositories/github/flyteorg/flyte?days=30&target_branch=master");
    assert_eq!(numbers, [2, 5, 4]);
    let (_, _, numbers, _) = listed("/api/repositories/github/flyteorg/flyte?days=365&target_branch=main");
    assert_eq!(numbers, [1]);

    let repositories = get(&data, "/api/repositories")["repositories"].clone();
    let counts = |name: &str| {
        let row = repositories.as_array().unwrap().iter().find(|r| r["name"] == name).unwrap();
        (row["open_pull_requests"].as_u64().unwrap(), row["stale_pull_requests"].as_u64().unwrap())
    };
    assert_eq!(counts("flyteorg/flyte · v1"), (3, 1));
    assert_eq!(counts("flyteorg/flyte · v2"), (0, 0));
    assert_eq!(counts("flyteorg/flytekit"), (0, 0));

    // Every pull request table marks stale ones, such as a person's list.
    let bob = get(&data, "/api/users/github/bob/history?days=all");
    let bob_prs = bob["pull_requests"].as_array().unwrap();
    assert!(bob_prs.iter().any(|pr| pr["number"] == 4 && pr["stale"] == true));
    assert!(bob_prs.iter().all(|pr| pr["number"] == 4 || pr["stale"] == false));
}

#[test]
fn page_paths_and_stable_ids() {
    let data = dataset();
    // Pages address people and repositories by provider and name, in any case.
    let alice = get(&data, "/api/users/github/alice?days=all");
    assert_eq!(alice["contributor"]["id"], "github/alice");
    assert_eq!(get(&data, "/api/users/GitHub/Alice?days=all")["contributor"]["login"], "alice");
    let repo = get(&data, "/api/repositories/github/FlyteOrg/Flyte?days=365");
    assert_eq!(repo["repository"]["id"], "github/flyteorg/flyte");
    // Older links with stable IDs still resolve, and filters echo the page path.
    assert_eq!(get(&data, "/api/users/github%3A1?days=all")["contributor"]["id"], "github/alice");
    assert_eq!(get(&data, "/api/repositories/github.com%3AR1?days=365")["repository"]["id"], "github/flyteorg/flyte");
    let filtered = get(&data, "/api/users/github/alice?days=all&repository_id=github.com%3AR1");
    assert_eq!(filtered["filters"]["repository"], "github/flyteorg/flyte");
    let filtered = get(&data, "/api/dashboard?days=30&repository=github/flyteorg/flytekit");
    assert_eq!(filtered["summary"]["pull_requests_merged"], 0, "the bot's merged PR is not counted");
    let options = get(&data, "/api/users/github/alice?days=all")["repository_options"].clone();
    assert_eq!(options[0]["id"], "github/flyteorg/flyte");
    let companies = get(&data, "/api/companies?days=all&repository=github/flyteorg/flyte&target_branch=main");
    assert_eq!(companies["filters"]["repository"], "github/flyteorg/flyte");
}

#[test]
fn journey_dates_affiliations_by_first_contribution() {
    let config = tempfile::tempdir().unwrap();
    let companies = std::fs::read_to_string(fixtures().join("companies.yaml")).unwrap();
    std::fs::write(
        config.path().join("companies.yaml"),
        format!("{companies}- id: anyscale\n  canonical_name: Anyscale\n  website_url: https://anyscale.com\n"),
    )
    .unwrap();
    // Alice is active on October 1, 2, 3, and 5.
    let union = "Contributing from Union";
    let anyscale = "Contributing from Anyscale";
    let independent = "Independent contributor";
    let cases: [(&str, &[(&str, &str)]); 6] = [
        // The first period has no contributions, and the others start before their first one.
        (
            "  - {company: union, from: '2026-09-01', until: '2026-09-15'}
  - {company: independent, from: '2026-09-15', until: '2026-10-04'}
  - {company: union, from: '2026-10-04'}
",
            &[("2026-10-01", independent), ("2026-10-05", union)],
        ),
        // The undated company covers the days around a dated period.
        (
            "  - {company: anyscale}
  - {company: union, from: '2026-09-01', until: '2026-10-03'}
",
            &[("2026-10-01", union), ("2026-10-03", anyscale)],
        ),
        (
            "  - {company: anyscale}
  - {company: union, from: '2026-10-02', until: '2026-10-03'}
",
            &[("2026-10-01", anyscale), ("2026-10-02", union), ("2026-10-03", anyscale)],
        ),
        // No company covers the other days; only leaving one is an event.
        (
            "  - {company: union, from: '2026-10-02', until: '2026-10-03'}\n",
            &[("2026-10-02", union), ("2026-10-03", independent)],
        ),
        // Adjoining periods at one company are not a move.
        (
            "  - {company: union, from: '2026-09-01', until: '2026-10-02'}
  - {company: union, from: '2026-10-02'}
",
            &[("2026-10-01", union)],
        ),
        // One undated company never changes.
        ("  - {company: anyscale}\n", &[]),
    ];
    for (companies, expected) in cases {
        let affiliations = format!("affiliations:\n- username: alice\n  companies:\n{companies}");
        std::fs::write(config.path().join("affiliations.yaml"), affiliations).unwrap();
        let data = dataset_with_config(state(), config.path());
        let journey = get(&data, "/api/users/github/alice/journey");
        let entries: Vec<(&str, &str)> = journey["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "affiliation")
            .map(|e| (e["date"].as_str().unwrap(), e["title"].as_str().unwrap()))
            .collect();
        assert_eq!(entries, expected, "{companies}");
    }
}

#[test]
fn contributor_journey() {
    let data = dataset();
    let journey = get(&data, "/api/users/github/alice/journey");
    assert_eq!(journey["contributor"]["id"], "github/alice");
    assert_eq!(journey["span"]["first_date"], "2026-10-01");
    assert_eq!(journey["span"]["last_date"], "2026-10-05", "her last review");
    assert_eq!(journey["totals"]["pull_requests_merged"], 1);
    assert_eq!(journey["totals"]["reviews"], 2);
    assert_eq!(journey["totals"]["repositories"], 2);
    // Only ranks worth showing are reported; Alice leads every metric here.
    assert_eq!(journey["ranks"]["pull_requests_merged"]["tier"], "#1");
    assert_eq!(journey["ranks"]["reviews"]["of"], 2);
    let bob = get(&data, "/api/users/github/bob/journey");
    assert!(bob["ranks"].get("reviews").is_none(), "second of two is not a tier: {}", bob["ranks"]);
    assert!(bob["ranks"].get("pull_requests_merged").is_none(), "no merged pull requests, no rank");
    assert_eq!(bob["ranks"]["commits"]["tier"], "#1", "a tie shares the rank");

    let titles: Vec<(&str, &str)> = journey["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["date"].as_str().unwrap(), e["title"].as_str().unwrap()))
        .collect();
    assert_eq!(titles[0], ("2026-10-01", "First contribution to flyteorg/flyte"));
    assert!(titles.contains(&("2026-10-01", "First pull request opened")));
    assert!(titles.contains(&("2026-10-01", "First AI-assisted commit")));
    assert!(titles.contains(&("2026-10-02", "First pull request merged")));
    assert!(titles.contains(&("2026-10-03", "First pull request reviewed")));
    assert!(titles.contains(&("2026-10-05", "First contribution to flyteorg/flytekit")), "{titles:?}");
    assert_eq!(titles.last().unwrap(), &("2026-10-05", "Latest recorded activity"));
    assert!(titles.windows(2).all(|w| w[0].0 <= w[1].0), "oldest first");
    let merged =
        journey["timeline"].as_array().unwrap().iter().find(|e| e["title"] == "First pull request merged").unwrap();
    assert_eq!(merged["url"], "https://github.com/flyteorg/flyte/pull/1");

    let badge =
        |key: &str| journey["achievements"].as_array().unwrap().iter().find(|a| a["key"] == key).unwrap().clone();
    assert_eq!(badge("first_merge")["unlocked_at"], "2026-10-02");
    assert_eq!(badge("ai_pioneer")["unlocked"], true);
    assert_eq!(badge("century")["unlocked"], false);
    assert_eq!(badge("century")["value"], 1);
    assert_eq!(badge("century")["target"], 100);
    assert_eq!(badge("repositories_3")["value"], 2);
    assert_eq!(badge("early_adopter")["unlocked"], false);

    assert_eq!(journey["monthly"][0]["date"], "2026-10");
    assert_eq!(journey["highlights"]["busiest_month"]["month"], "2026-10");
    assert_eq!(journey["highlights"]["longest_streak"]["months"], 1);
    assert_eq!(get(&data, "/api/users/github%3A1/journey")["contributor"]["id"], "github/alice");
    assert_eq!(data.request("/api/users/github/nobody/journey", today()).unwrap_err().status, 404);
}

#[test]
fn audit_regressions_covered() {
    // 1. Branch-scoped new_human_contributors matches between repository_list and repository_detail.
    let data = dataset();
    let repos = get(&data, "/api/repositories")["repositories"].clone();
    let v2_list = repos.as_array().unwrap().iter().find(|r| r["name"] == "flyteorg/flyte · v2").unwrap();
    let v2_detail = get(&data, "/api/repositories/github/flyteorg/flyte?days=365&target_branch=main");
    let v1_list = repos.as_array().unwrap().iter().find(|r| r["name"] == "flyteorg/flyte · v1").unwrap();
    let v1_detail = get(&data, "/api/repositories/github/flyteorg/flyte?days=365&target_branch=master");
    assert_eq!(v2_list["summary"]["new_human_contributors"], 2, "Alice and co-author Bob on main");
    assert_eq!(v2_detail["summary"]["new_human_contributors"], 2);
    assert_eq!(v1_list["summary"]["new_human_contributors"], 1, "only Bob contributed on master");
    assert_eq!(v1_detail["summary"]["new_human_contributors"], 1);

    // 2. Case-insensitive company routes and multi-branch repo-wide option.
    let union = get(&data, "/api/companies/Union?days=all");
    assert_eq!(union["company"]["id"], "union");
    let options = union["repository_options"].as_array().unwrap();
    assert!(
        options.iter().any(|o| o["id"] == "github/flyteorg/flyte" && o["target_branch"] == ""),
        "multi-branch repo needs a repository-wide option for Overview links: {options:?}"
    );

    // 3. Mixed-case provider URL resolves.
    let claude = get(&data, "/api/ai-contributors/provider%3AClaude?days=all");
    assert_eq!(claude["summary"]["commits_ai_coauthored"], 1);

    // 4. Undated fallback persists alongside an active dated independent period; curated independent has name.
    let config = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("companies.yaml"),
        std::fs::read_to_string(fixtures().join("companies.yaml")).unwrap(),
    )
    .unwrap();
    std::fs::write(
        config.path().join("affiliations.yaml"),
        "affiliations:\n- username: alice\n  companies:\n  - company: union\n  - company: independent\n    from: '2026-10-03'\n",
    )
    .unwrap();
    let active_dated = dataset_with_config(state(), config.path());
    let alice = get(&active_dated, "/api/users/github/alice?days=all");
    assert_eq!(alice["contributor"]["affiliation"]["company_name"], "Independent");
    let history = alice["contributor"]["affiliation_history"].as_array().unwrap();
    assert_eq!(history.len(), 2, "both dated independent and undated union fallback must appear: {history:?}");
    let current_ids: Vec<&str> =
        history.iter().filter(|a| a["is_current"] == true).map(|a| a["company_id"].as_str().unwrap()).collect();
    assert_eq!(current_ids, ["independent"], "only the active dated period is current");
    let union_detail = get(&active_dated, "/api/companies/union?days=all");
    assert_eq!(union_detail["profile_matches"].as_array().unwrap().len(), 1);
    let journey = get(&active_dated, "/api/users/github/alice/journey");
    let aff_events: Vec<(&str, &str)> = journey["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "affiliation")
        .map(|e| (e["date"].as_str().unwrap(), e["title"].as_str().unwrap()))
        .collect();
    assert_eq!(aff_events, [("2026-10-01", "Contributing from Union"), ("2026-10-03", "Independent contributor")]);

    // 5. AI PR in range with an older commit is still attributed; bot open PRs excluded; committer-only days=all works.
    let mut s = state();
    s.contributors.push(person("github:4", "committer-only", "Committer Only", "HUMAN"));
    s.pull_requests.push(PullRequest {
        repository_id: "github.com:R2".into(),
        provider_id: "201".into(),
        number: 4,
        author_contributor_id: "github:3".into(),
        title: "Open bot PR".into(),
        state: "open".into(),
        created_at: ts("2026-07-01T00:00:00Z"),
        updated_at: ts("2026-07-01T00:00:00Z"),
        target_branch: "master".into(),
        ..PullRequest::default()
    });
    // PR opened on Oct 9 linking a commit from Aug 1 (outside 30-day window).
    s.pull_requests.push(PullRequest {
        repository_id: "github.com:R1".into(),
        provider_id: "102".into(),
        number: 10,
        author_contributor_id: "github:1".into(),
        title: "Old branch with AI".into(),
        state: "open".into(),
        created_at: ts("2026-10-09T10:00:00Z"),
        target_branch: "main".into(),
        ..PullRequest::default()
    });
    s.commits.push(Commit {
        repository_id: "github.com:R1".into(),
        sha: "e".repeat(40),
        author_contributor_id: "github:1".into(),
        committer_contributor_id: "github:4".into(),
        committed_at: ts("2026-08-01T10:00:00Z"),
        message: "Old AI commit\n\nAssisted-By: Codex".into(),
        ..Commit::default()
    });
    s.pull_request_commits.push(PullRequestCommit {
        repository_id: "github.com:R1".into(),
        pull_request_id: "102".into(),
        commit_sha: "e".repeat(40),
    });
    let extended = dataset_of(s);
    // Bot's open PR is excluded from open/stale counts.
    let repos = get(&extended, "/api/repositories")["repositories"].clone();
    let flytekit = repos.as_array().unwrap().iter().find(|r| r["name"] == "flyteorg/flytekit").unwrap();
    assert_eq!(flytekit["open_pull_requests"], 0);
    assert_eq!(flytekit["stale_pull_requests"], 0);
    // AI dashboard (30d) sees Codex via the Oct 9 PR even though the commit was Aug 1.
    let ai_dash = get(&extended, "/api/ai-dashboard?days=30");
    let codex = ai_dash["ai_top_contributors"].as_array().unwrap().iter().find(|r| r["provider"] == "Codex").unwrap();
    assert_eq!(codex["pull_requests_with_ai"], 1);
    assert_eq!(codex["commits_with_ai"], 0);
    // Committer-only contributor with days=all sees their Aug 1 commit.
    let committer = get(&extended, "/api/users/github/committer-only/history?days=all");
    assert_eq!(committer["summary"]["commits_committed"], 1);
    assert_eq!(committer["commits"].as_array().unwrap().len(), 1);
    // contributor_detail filtered by repository only returns that repository in repository_activity.
    let alice_filtered = get(&extended, "/api/users/github/alice?days=all&repository=github/flyteorg/flyte");
    let act_repos: Vec<&str> =
        alice_filtered["repository_activity"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert!(act_repos.iter().all(|id| *id == "github/flyteorg/flyte"), "{act_repos:?}");
}
