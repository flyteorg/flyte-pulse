//! The precomputed, compact dataset the browser downloads (postcard encoded).
//!
//! The site and the WebAssembly module are built and deployed together, so the
//! format is versioned by a magic header instead of staying backward compatible.
//! Index fields refer to positions in the snapshot tables; [`NONE`] marks a
//! missing reference.

use serde::{Deserialize, Serialize};

use crate::state::{Language, TargetBranch};

pub const MAGIC: &[u8; 8] = b"PULSE\x00\x00\x07";
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub meta: Meta,
    pub repositories: Vec<Repo>,
    pub contributors: Vec<Person>,
    /// Metric participants without a contributor row, such as `ai-model:<key>`
    /// and `ai-provider:<name>`. Key index `contributors.len() + i` refers to `extra_keys[i]`.
    pub extra_keys: Vec<String>,
    /// Target branch names; index 0 is the empty string (no branch).
    pub branches: Vec<String>,
    pub companies: Vec<Company>,
    pub metrics: Vec<Metric>,
    pub company_metrics: Vec<CompanyMetric>,
    pub company_coverage: Vec<Coverage>,
    pub ai_identities: Vec<AiIdentity>,
    pub pull_requests: Vec<Pr>,
    pub commits: Vec<CommitRecord>,
    /// (pull request index, commit index)
    pub pr_commits: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Meta {
    pub version: String,
    /// Unix seconds when the snapshot was built.
    pub generated_at: i64,
    /// Unix seconds when the collected state was last updated.
    pub raw_generated_at: i64,
    pub raw_version: String,
    pub catalog_revision: String,
    pub mapping_revision: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Repo {
    pub id: String,
    pub owner: String,
    pub name: String,
    pub module: String,
    pub status: String,
    pub target_branches: Vec<TargetBranch>,
    pub languages: Vec<Language>,
}

impl Repo {
    pub fn full_name(&self) -> String {
        if self.owner.is_empty() && self.name.is_empty() {
            self.id.clone()
        } else {
            format!("{}/{}", self.owner, self.name)
        }
    }

    /// The page path `<provider>/<owner>/<name>`, such as `github/flyteorg/flyte`;
    /// the stable ID when the repository has no name.
    pub fn path(&self) -> String {
        if self.owner.is_empty() && self.name.is_empty() {
            return self.id.clone();
        }
        let host = self.id.split_once(':').map_or("", |(host, _)| host);
        format!("{}/{}/{}", provider_slug(host), self.owner, self.name)
    }

    pub fn status_label(&self) -> &str {
        if self.status.is_empty() { "UNKNOWN" } else { &self.status }
    }

    /// The rows a repository shows: one per target branch when several are tracked,
    /// otherwise a single repository-wide row (`None`).
    pub fn branch_views(&self) -> Vec<Option<&TargetBranch>> {
        if self.target_branches.len() > 1 { self.target_branches.iter().map(Some).collect() } else { vec![None] }
    }
}

/// The provider word page paths start with: `github.com` and `github` both give
/// `github`; a self-hosted provider keeps its host.
pub fn provider_slug(host: &str) -> &str {
    host.strip_suffix(".com").unwrap_or(host)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub login: String,
    pub display_name: String,
    pub profile_url: String,
    pub kind: String,
    pub kind_source: String,
    pub profile_company: String,
    pub is_bot: bool,
    /// Current affiliation at build time (profile match or curated mapping).
    pub affiliation: Affiliation,
    /// Curated affiliations (dated periods and any undated fallback).
    pub affiliations: Vec<Affiliation>,
    /// Day ranges (`[start, end)`) at a maintainer company; activity on other days is
    /// community activity.
    pub maintainer_days: Vec<(i32, i32)>,
}

impl Person {
    /// The page path `<provider>/<login>`, such as `github/octocat`; the stable ID
    /// when the account has no login.
    pub fn path(&self) -> String {
        if self.login.is_empty() {
            return self.id.clone();
        }
        let provider = self.id.split_once(':').map_or("", |(provider, _)| provider);
        format!("{}/{}", provider_slug(provider), self.login)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Affiliation {
    pub contributor_id: String,
    pub company_id: String,
    pub company_name: String,
    pub website_url: String,
    pub status: String,
    pub source: String,
    pub reviewed: bool,
    pub observed_at: String,
    pub evidence: String,
    pub valid_from: String,
    pub valid_until: String,
    pub conflict: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Company {
    pub id: String,
    pub canonical_name: String,
    pub aliases: Vec<String>,
    pub website_url: String,
    pub maintainer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum MetricKind {
    PullRequestsCreated,
    PullRequestsMerged,
    Commits,
    Additions,
    Deletions,
    SharedAdditions,
    SharedDeletions,
    /// Pull requests reviewed: each reviewer counts once per pull request, on the
    /// day of their first review.
    Reviews,
}

/// Daily activity per repository, contributor key, metric, and optional branch.
/// Rows with `branch == 0` are repository-wide; branch rows repeat the same
/// activity scoped to one configured target branch.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Metric {
    pub date: i32,
    pub repo: u32,
    pub key: u32,
    pub kind: MetricKind,
    pub branch: u32,
    pub value: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum CompanyMetricKind {
    Commits,
    PullRequestsOpened,
    PullRequestsMerged,
    SharedAdditions,
    SharedDeletions,
    Reviews,
}

impl CompanyMetricKind {
    pub const ALL: [CompanyMetricKind; 6] = [
        Self::Commits,
        Self::PullRequestsOpened,
        Self::PullRequestsMerged,
        Self::SharedAdditions,
        Self::SharedDeletions,
        Self::Reviews,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Commits => "commits",
            Self::PullRequestsOpened => "pull_requests_opened",
            Self::PullRequestsMerged => "pull_requests_merged",
            Self::SharedAdditions => "shared_additions",
            Self::SharedDeletions => "shared_deletions",
            Self::Reviews => "reviews",
        }
    }
}

/// Deduplicated company credit. `company` indexes `companies`; `companies.len()`
/// means Independent.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CompanyMetric {
    pub date: i32,
    pub repo: u32,
    pub branch: u32,
    pub company: u32,
    pub kind: CompanyMetricKind,
    pub value: i64,
}

/// Events in scope versus events whose credited people all have curated mappings.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Coverage {
    pub date: i32,
    pub repo: u32,
    pub branch: u32,
    pub kind: CompanyMetricKind,
    pub value: i64,
    pub reviewed: i64,
}

/// An AI model or tool. Point releases share a key (`claude:opus 4`) and differ
/// only in `version`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AiIdentity {
    pub key: String,
    pub provider: String,
    /// Model family and major version, such as `Opus 4`; empty for a tool.
    pub model: String,
    pub name: String,
    /// The exact version named, such as `4.5`, or empty.
    pub version: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pr {
    pub repo: u32,
    pub provider_id: String,
    pub number: u64,
    /// Contributor key index of the author.
    pub author: u32,
    pub title: String,
    pub state: String,
    pub created_at: Option<i64>,
    pub merged_at: Option<i64>,
    /// First review by someone other than the author; reviews by bots and AI
    /// accounts do not count. The pull request was reviewed if this is no later
    /// than `merged_at`.
    pub first_review_at: Option<i64>,
    pub branch: u32,
    pub additions: i64,
    pub deletions: i64,
    pub commit_count: u64,
    /// AI identity of an author classified as AI (identity kind), else NONE.
    pub author_ai_identity: u32,
    /// AI identity if the author is AI by kind or by name, else NONE.
    pub author_provider_identity: u32,
    /// GitHub's last update: pushes, comments, reviews, labels, and state changes.
    pub updated_at: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AiName {
    /// The trailer's display name.
    pub name: String,
    /// Contributor key index of a matching AI contributor, else NONE.
    pub contributor: u32,
    pub identity: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Trailer {
    pub co_authored: bool,
    /// Contributor key index the trailer resolves to, else NONE.
    pub resolved: u32,
    /// AI identity the trailer names, else NONE.
    pub ai_identity: u32,
}

/// How an AI took part in a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AiRole {
    /// The commit author is an AI account.
    Author,
    /// Named in a `Co-Authored-By` trailer.
    CoAuthor,
    /// Named in an `Assisted-By` trailer.
    Assistant,
}

impl AiRole {
    pub const ALL: [AiRole; 3] = [AiRole::Author, AiRole::CoAuthor, AiRole::Assistant];

    /// Position in per-role arrays.
    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CommitAi {
    /// The commit author's identity kind is AI.
    pub ai_author: bool,
    pub ai_author_identity: u32,
    /// AI identity if the author is AI by kind or by name, else NONE.
    pub author_provider_identity: u32,
    pub coauthors: Vec<AiName>,
    pub assistants: Vec<AiName>,
    pub has_coauthor_trailer: bool,
    pub has_assisted_trailer: bool,
    pub trailers: Vec<Trailer>,
}

impl CommitAi {
    /// The roles AIs played in the commit, in [`AiRole::ALL`] order.
    pub fn roles(&self) -> impl Iterator<Item = AiRole> + '_ {
        [
            (self.ai_author, AiRole::Author),
            (!self.coauthors.is_empty(), AiRole::CoAuthor),
            (!self.assistants.is_empty(), AiRole::Assistant),
        ]
        .into_iter()
        .filter_map(|(present, role)| present.then_some(role))
    }

    /// Every AI attribution as `(role, AI identity, contributor key)`: the AI author
    /// (`author` is the commit's author key), then co-authors, then assistants.
    pub fn attributions(&self, author: u32) -> impl Iterator<Item = (AiRole, u32, u32)> + '_ {
        self.ai_author
            .then_some((AiRole::Author, self.ai_author_identity, author))
            .into_iter()
            .chain(self.coauthors.iter().map(|n| (AiRole::CoAuthor, n.identity, n.contributor)))
            .chain(self.assistants.iter().map(|n| (AiRole::Assistant, n.identity, n.contributor)))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CommitRecord {
    pub repo: u32,
    pub sha: [u8; 20],
    pub author: u32,
    pub committer: u32,
    /// Git names, kept only when the identity has no contributor row.
    pub author_name: String,
    pub committer_name: String,
    pub committed_at: Option<i64>,
    pub subject: String,
    /// Present when the commit has an AI author, an AI-like author name, or trailers.
    pub ai: Option<Box<CommitAi>>,
}

impl CommitRecord {
    pub fn sha_hex(&self) -> String {
        self.sha.iter().map(|b| format!("{b:02x}")).collect()
    }
}

pub fn parse_sha(value: &str) -> Option<[u8; 20]> {
    if value.len() != 40 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut sha = [0u8; 20];
    for (index, byte) in sha.iter_mut().enumerate() {
        *byte = u8::from_str_radix(value.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(sha)
}

#[derive(Debug)]
pub struct DecodeError(pub String);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

impl Snapshot {
    pub fn encode(&self) -> Result<Vec<u8>, DecodeError> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(postcard::to_allocvec(self).map_err(|e| DecodeError(e.to_string()))?);
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let payload = bytes
            .strip_prefix(MAGIC.as_slice())
            .ok_or_else(|| DecodeError("not a Pulse snapshot, or built for a different version of the site".into()))?;
        let snapshot: Self =
            postcard::from_bytes(payload).map_err(|e| DecodeError(format!("invalid snapshot: {e}")))?;
        snapshot.validate()?;
        Ok(snapshot)
    }

    fn validate(&self) -> Result<(), DecodeError> {
        let check = |index: u32, len: usize, field: &str| -> Result<(), DecodeError> {
            if (index as usize) < len {
                Ok(())
            } else {
                Err(DecodeError(format!("invalid snapshot: {field} index {index} out of bounds (len {len})")))
            }
        };
        let check_opt = |index: u32, len: usize, field: &str| -> Result<(), DecodeError> {
            if index == NONE { Ok(()) } else { check(index, len, field) }
        };
        let repos = self.repositories.len();
        let branches = self.branches.len();
        let keys = self.contributors.len() + self.extra_keys.len();
        let companies = self.companies.len() + 1;
        let ai_ids = self.ai_identities.len();
        let prs = self.pull_requests.len();
        let commits = self.commits.len();

        for row in &self.metrics {
            check(row.repo, repos, "metric.repo")?;
            check(row.branch, branches, "metric.branch")?;
            check_opt(row.key, keys, "metric.key")?;
        }
        for row in &self.company_metrics {
            check(row.repo, repos, "company_metric.repo")?;
            check(row.branch, branches, "company_metric.branch")?;
            check(row.company, companies, "company_metric.company")?;
        }
        for row in &self.company_coverage {
            check(row.repo, repos, "company_coverage.repo")?;
            check(row.branch, branches, "company_coverage.branch")?;
        }
        for pr in &self.pull_requests {
            check(pr.repo, repos, "pull_request.repo")?;
            check(pr.branch, branches, "pull_request.branch")?;
            check_opt(pr.author, keys, "pull_request.author")?;
            check_opt(pr.author_ai_identity, ai_ids, "pull_request.author_ai_identity")?;
            check_opt(pr.author_provider_identity, ai_ids, "pull_request.author_provider_identity")?;
        }
        for commit in &self.commits {
            check(commit.repo, repos, "commit.repo")?;
            check_opt(commit.author, keys, "commit.author")?;
            check_opt(commit.committer, keys, "commit.committer")?;
            if let Some(ai) = &commit.ai {
                check_opt(ai.ai_author_identity, ai_ids, "commit.ai.ai_author_identity")?;
                check_opt(ai.author_provider_identity, ai_ids, "commit.ai.author_provider_identity")?;
                for name in ai.coauthors.iter().chain(&ai.assistants) {
                    check_opt(name.contributor, keys, "commit.ai.name.contributor")?;
                    check(name.identity, ai_ids, "commit.ai.name.identity")?;
                }
                for trailer in &ai.trailers {
                    check_opt(trailer.resolved, keys, "commit.ai.trailer.resolved")?;
                    check_opt(trailer.ai_identity, ai_ids, "commit.ai.trailer.ai_identity")?;
                }
            }
        }
        for &(pr, commit) in &self.pr_commits {
            check(pr, prs, "pr_commits.pr")?;
            check(commit, commits, "pr_commits.commit")?;
        }
        Ok(())
    }
}
