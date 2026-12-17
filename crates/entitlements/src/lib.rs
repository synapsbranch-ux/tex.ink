//! Entitlements: the single place that decides which plan applies to a
//! workspace and what its limits are. The API, collaboration, the compile
//! scheduler and the admin console all call [`resolve_for_workspace`] or
//! [`resolve_for_user`].

use serde::Serialize;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::billing::{PlanGrant, Subscription, SubscriptionStatus};
use texink_db::lifetime::LifetimeLicense;
use texink_db::plans::PlanLimits;
use texink_db::{Db, DbResult};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

pub const FREE_PLAN: &str = "free";

/// Most seats lifetime licences give one workspace, stacked.
pub const LIFETIME_MAX_SEATS: i32 = 10;

/// The lifetime deal tiers. Each is a one-time payment for a plan that
/// lasts the life of the product; tiers stack on one workspace.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LifetimeTier {
    Solo,
    Duo,
    Team,
}

impl LifetimeTier {
    pub const ALL: [Self; 3] = [Self::Solo, Self::Duo, Self::Team];

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Solo => "solo",
            Self::Duo => "duo",
            Self::Team => "team",
        }
    }

    /// The `plan_limits` row the tier resolves to.
    pub fn plan(self) -> &'static str {
        match self {
            Self::Solo => "lifetime_solo",
            Self::Duo => "lifetime_duo",
            Self::Team => "lifetime_team",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Solo => "Solo",
            Self::Duo => "Duo",
            Self::Team => "Team",
        }
    }

    pub fn seats(self) -> i32 {
        match self {
            Self::Solo => 1,
            Self::Duo => 3,
            Self::Team => 10,
        }
    }

    /// The one-time price, in US cents.
    pub fn price_cents(self) -> i32 {
        match self {
            Self::Solo => 6_900,
            Self::Duo => 13_900,
            Self::Team => 24_900,
        }
    }

    /// Duo and Team are for a team workspace; Solo for a personal one.
    pub fn for_teams(self) -> bool {
        self != Self::Solo
    }
}

/// Where the effective plan comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanSource {
    /// No subscription or grant: the free plan.
    Default,
    Subscription {
        id: Uuid,
        status: String,
        /// The subscription ends at the end of the paid period.
        cancel_at_period_end: bool,
        #[serde(with = "time::serde::rfc3339")]
        #[schema(value_type = String, format = DateTime)]
        current_period_end: OffsetDateTime,
        /// Set during a payment grace period.
        #[serde(with = "time::serde::rfc3339::option")]
        #[schema(value_type = Option<String>, format = DateTime)]
        grace_until: Option<OffsetDateTime>,
    },
    Grant {
        id: Uuid,
        reason: String,
        #[serde(with = "time::serde::rfc3339::option")]
        #[schema(value_type = Option<String>, format = DateTime)]
        ends_at: Option<OffsetDateTime>,
    },
    /// One or more lifetime licences, stacked.
    Lifetime {
        /// The highest tier held: `solo`, `duo` or `team`.
        tier: String,
        /// Active licences on the workspace.
        licenses: i32,
    },
}

/// Effective limits for a workspace, with per-seat values already
/// multiplied out. `None` means unlimited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Entitlements {
    pub plan: String,
    pub plan_name: String,
    pub source: PlanSource,
    pub seats: i32,
    pub max_projects: Option<i32>,
    pub compile_timeout_secs: i32,
    pub concurrent_compiles: i32,
    pub compile_weight: i32,
    pub collaborators_per_project: Option<i32>,
    pub history_days: Option<i32>,
    pub storage_bytes: i64,
    pub ai_credits_monthly: i64,
    pub images_monthly: i64,
    pub personal_access_tokens: i32,
    pub mcp_write: bool,
    pub github_sync: bool,
    pub zotero: bool,
    pub team_features: bool,
}

/// A feature a plan may or may not include.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    McpWrite,
    GithubSync,
    Zotero,
    TeamFeatures,
}

impl Feature {
    pub fn code(self) -> &'static str {
        match self {
            Self::McpWrite => "mcp_write",
            Self::GithubSync => "github_sync",
            Self::Zotero => "zotero",
            Self::TeamFeatures => "team_features",
        }
    }
}

impl Entitlements {
    pub fn has(&self, feature: Feature) -> bool {
        match feature {
            Feature::McpWrite => self.mcp_write,
            Feature::GithubSync => self.github_sync,
            Feature::Zotero => self.zotero,
            Feature::TeamFeatures => self.team_features,
        }
    }

    /// Refuses with `feature_not_in_plan` naming the feature.
    pub fn require(&self, feature: Feature) -> Result<(), ApiError> {
        if self.has(feature) {
            return Ok(());
        }
        Err(ApiError::limit(
            ErrorCode::FeatureNotInPlan,
            feature.code(),
            format!("the {} plan does not include this feature", self.plan_name),
        ))
    }

    /// Refuses with `limit_reached` when adding `adding` to `used` would
    /// exceed `limit`. `None` is unlimited.
    pub fn check_limit(
        &self,
        limit_name: &'static str,
        used: i64,
        adding: i64,
        limit: Option<i64>,
    ) -> Result<(), ApiError> {
        match limit {
            Some(max) if used + adding > max => Err(ApiError::limit(
                ErrorCode::LimitReached,
                limit_name,
                format!("the {} plan allows {max} for {limit_name}", self.plan_name),
            )),
            _ => Ok(()),
        }
    }
}

/// A subscription keeps its rights while active or trialing, while past
/// due within the grace period, and until the end of the paid period once
/// cancelled.
pub fn subscription_grants_rights(sub: &Subscription, now: OffsetDateTime) -> bool {
    match sub.status {
        SubscriptionStatus::Active | SubscriptionStatus::Trialing => true,
        SubscriptionStatus::PastDue => sub.grace_until.is_none_or(|until| until > now),
        SubscriptionStatus::Canceled => sub.current_period_end > now,
        SubscriptionStatus::Incomplete | SubscriptionStatus::Unpaid => false,
    }
}

pub fn grant_is_active(grant: &PlanGrant, now: OffsetDateTime) -> bool {
    grant.revoked_at.is_none()
        && grant.starts_at <= now
        && grant.ends_at.is_none_or(|end| end > now)
}

/// Picks the best plan among active subscriptions and grants. Plans rank
/// by monthly price; on a tie a subscription wins over a grant.
pub fn resolve(
    plans: &[PlanLimits],
    subscriptions: &[Subscription],
    grants: &[PlanGrant],
    now: OffsetDateTime,
) -> Option<Entitlements> {
    resolve_with_lifetime(plans, subscriptions, grants, &[], now)
}

/// What a workspace's active lifetime licences add up to: the highest tier,
/// the stacked seats (at most [`LIFETIME_MAX_SEATS`]) and storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifetimeStack {
    pub tier: LifetimeTier,
    pub seats: i32,
    pub storage_bytes: i64,
    pub licenses: i32,
}

pub fn lifetime_stack(plans: &[PlanLimits], licenses: &[LifetimeLicense]) -> Option<LifetimeStack> {
    let tiers: Vec<LifetimeTier> = licenses
        .iter()
        .filter(|l| l.status == "active")
        .filter_map(|l| LifetimeTier::parse(&l.tier))
        .collect();
    let tier = tiers.iter().copied().max()?;
    let storage = |t: LifetimeTier| {
        plans
            .iter()
            .find(|p| p.plan == t.plan())
            .map_or(0, |p| p.storage_bytes)
    };
    Some(LifetimeStack {
        tier,
        seats: tiers
            .iter()
            .map(|t| t.seats())
            .sum::<i32>()
            .min(LIFETIME_MAX_SEATS),
        storage_bytes: tiers.iter().map(|t| storage(*t)).sum(),
        licenses: i32::try_from(tiers.len()).unwrap_or(i32::MAX),
    })
}

/// [`resolve`], with the workspace's lifetime licences as one more
/// candidate.
pub fn resolve_with_lifetime(
    plans: &[PlanLimits],
    subscriptions: &[Subscription],
    grants: &[PlanGrant],
    lifetimes: &[LifetimeLicense],
    now: OffsetDateTime,
) -> Option<Entitlements> {
    let find = |name: &str| plans.iter().find(|p| p.plan == name);
    // (plan, seats, tie-break, source); a higher tie-break wins on equal rank.
    let mut candidates: Vec<(&PlanLimits, i32, u8, PlanSource)> = Vec::new();

    for sub in subscriptions
        .iter()
        .filter(|s| subscription_grants_rights(s, now))
    {
        if let Some(plan) = find(&sub.plan) {
            candidates.push((
                plan,
                sub.seats,
                2,
                PlanSource::Subscription {
                    id: sub.id,
                    status: format!("{:?}", sub.status).to_lowercase(),
                    cancel_at_period_end: sub.cancel_at_period_end
                        || sub.status == SubscriptionStatus::Canceled,
                    current_period_end: sub.current_period_end,
                    grace_until: (sub.status == SubscriptionStatus::PastDue)
                        .then_some(sub.grace_until)
                        .flatten(),
                },
            ));
        }
    }
    for grant in grants.iter().filter(|g| grant_is_active(g, now)) {
        if let Some(plan) = find(&grant.plan) {
            candidates.push((
                plan,
                grant.seats,
                1,
                PlanSource::Grant {
                    id: grant.id,
                    reason: grant.reason.clone(),
                    ends_at: grant.ends_at,
                },
            ));
        }
    }
    let stack = lifetime_stack(plans, lifetimes);
    if let Some(stack) = &stack
        && let Some(plan) = find(stack.tier.plan())
    {
        candidates.push((
            plan,
            stack.seats,
            1,
            PlanSource::Lifetime {
                tier: stack.tier.code().to_owned(),
                licenses: stack.licenses,
            },
        ));
    }
    if let Some(free) = find(FREE_PLAN) {
        candidates.push((free, 1, 0, PlanSource::Default));
    }
    let rank = |plan: &PlanLimits, seats: i32| {
        i64::from(plan.price_monthly_cents)
            * i64::from(if plan.per_seat { seats.max(1) } else { 1 })
    };
    candidates
        .into_iter()
        .max_by_key(|(plan, seats, tie, _)| (rank(plan, *seats), *tie))
        .map(|(plan, seats, _, source)| {
            let lifetime = matches!(source, PlanSource::Lifetime { .. });
            let mut e = apply(plan, seats, source);
            if lifetime && let Some(stack) = &stack {
                // Stacked licences add their storage up.
                e.storage_bytes = e.storage_bytes.max(stack.storage_bytes);
            }
            e
        })
}

fn apply(plan: &PlanLimits, seats: i32, source: PlanSource) -> Entitlements {
    let seats = if plan.per_seat { seats.max(1) } else { 1 };
    let per_seat = |value: i64| {
        if plan.per_seat {
            value * i64::from(seats)
        } else {
            value
        }
    };
    Entitlements {
        plan: plan.plan.clone(),
        plan_name: plan.display_name.clone(),
        source,
        seats,
        max_projects: plan.max_projects,
        compile_timeout_secs: plan.compile_timeout_secs,
        concurrent_compiles: plan.concurrent_compiles,
        compile_weight: plan.compile_weight,
        collaborators_per_project: plan.collaborators_per_project,
        history_days: plan.history_days,
        storage_bytes: plan.storage_bytes + plan.storage_bytes_per_seat * i64::from(seats),
        ai_credits_monthly: per_seat(i64::from(plan.ai_credits_monthly)),
        images_monthly: per_seat(i64::from(plan.images_monthly)),
        personal_access_tokens: plan.personal_access_tokens,
        mcp_write: plan.mcp_write,
        github_sync: plan.github_sync,
        zotero: plan.zotero,
        team_features: plan.team_features,
    }
}

/// Resolves the entitlements of a workspace from the database.
pub async fn resolve_for_workspace(db: &Db, workspace_id: Uuid) -> Result<Entitlements, ApiError> {
    let (plans, subscriptions, grants) = load(db, workspace_id).await?;
    let lifetimes = db.lifetime().active_for(workspace_id).await?;
    resolve_with_lifetime(
        &plans,
        &subscriptions,
        &grants,
        &lifetimes,
        OffsetDateTime::now_utc(),
    )
    .ok_or_else(|| ApiError::internal("plan_limits has no free plan"))
}

/// Resolves the entitlements of a user's personal workspace.
pub async fn resolve_for_user(db: &Db, user_id: Uuid) -> Result<Entitlements, ApiError> {
    let workspace = db.users().personal_workspace(user_id).await?;
    resolve_for_workspace(db, workspace).await
}

async fn load(
    db: &Db,
    workspace_id: Uuid,
) -> DbResult<(Vec<PlanLimits>, Vec<Subscription>, Vec<PlanGrant>)> {
    Ok((
        db.plans().list_all().await?,
        db.billing().subscriptions_for(workspace_id).await?,
        db.billing().grants_for(workspace_id).await?,
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use time::Duration;
    use time::macros::datetime;

    use super::*;
    use texink_db::billing::BillingPeriod;

    const NOW: OffsetDateTime = datetime!(2026-12-12 12:00 UTC);

    fn plan(name: &str, price: i32, per_seat: bool) -> PlanLimits {
        PlanLimits {
            plan: name.into(),
            display_name: name.to_uppercase(),
            custom: false,
            per_seat,
            price_monthly_cents: price,
            price_annual_monthly_cents: price,
            max_projects: None,
            compile_timeout_secs: if price == 0 { 20 } else { 240 },
            concurrent_compiles: 1,
            compile_weight: 1,
            collaborators_per_project: (price == 0).then_some(1),
            history_days: (price == 0).then_some(7),
            storage_bytes: 100,
            storage_bytes_per_seat: if per_seat { 10 } else { 0 },
            ai_credits_monthly: 1000,
            images_monthly: 10,
            personal_access_tokens: 2,
            mcp_write: price > 0,
            github_sync: price > 0,
            zotero: true,
            team_features: per_seat,
        }
    }

    fn plans() -> Vec<PlanLimits> {
        vec![
            plan("free", 0, false),
            plan("pro", 3000, false),
            plan("team", 10000, true),
        ]
    }

    fn sub(plan: &str, status: SubscriptionStatus, period_end: OffsetDateTime) -> Subscription {
        Subscription {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            plan: plan.into(),
            status,
            period: BillingPeriod::Monthly,
            seats: 1,
            current_period_end: period_end,
            cancel_at_period_end: false,
            grace_until: None,
        }
    }

    #[test]
    fn nothing_means_free() {
        let e = resolve(&plans(), &[], &[], NOW).unwrap();
        assert_eq!(e.plan, "free");
        assert_eq!(e.source, PlanSource::Default);
        assert_eq!(
            e.require(Feature::GithubSync).unwrap_err().code(),
            ErrorCode::FeatureNotInPlan
        );
    }

    #[test]
    fn active_subscription_applies() {
        let e = resolve(
            &plans(),
            &[sub("pro", SubscriptionStatus::Active, NOW)],
            &[],
            NOW,
        )
        .unwrap();
        assert_eq!(e.plan, "pro");
        e.require(Feature::GithubSync).unwrap();
    }

    #[test]
    fn cancelled_keeps_rights_until_period_end() {
        let later = NOW + Duration::days(3);
        let e = resolve(
            &plans(),
            &[sub("pro", SubscriptionStatus::Canceled, later)],
            &[],
            NOW,
        )
        .unwrap();
        assert_eq!(e.plan, "pro");
        assert!(matches!(
            e.source,
            PlanSource::Subscription {
                cancel_at_period_end: true,
                ..
            }
        ));
        let ended = NOW - Duration::seconds(1);
        let e = resolve(
            &plans(),
            &[sub("pro", SubscriptionStatus::Canceled, ended)],
            &[],
            NOW,
        )
        .unwrap();
        assert_eq!(e.plan, "free");
    }

    #[test]
    fn past_due_holds_during_grace_only() {
        let mut s = sub("pro", SubscriptionStatus::PastDue, NOW);
        s.grace_until = Some(NOW + Duration::days(2));
        assert_eq!(
            resolve(&plans(), &[s.clone()], &[], NOW).unwrap().plan,
            "pro"
        );
        s.grace_until = Some(NOW - Duration::days(1));
        assert_eq!(resolve(&plans(), &[s], &[], NOW).unwrap().plan, "free");
        let unpaid = sub("pro", SubscriptionStatus::Unpaid, NOW + Duration::days(9));
        assert_eq!(resolve(&plans(), &[unpaid], &[], NOW).unwrap().plan, "free");
    }

    #[test]
    fn grants_apply_while_active_and_best_plan_wins() {
        let grant = PlanGrant {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            plan: "team".into(),
            seats: 3,
            reason: "contract".into(),
            starts_at: NOW - Duration::days(1),
            ends_at: Some(NOW + Duration::days(30)),
            revoked_at: None,
        };
        let e = resolve(
            &plans(),
            &[sub("pro", SubscriptionStatus::Active, NOW)],
            std::slice::from_ref(&grant),
            NOW,
        )
        .unwrap();
        assert_eq!(e.plan, "team");
        assert_eq!(e.seats, 3);
        assert_eq!(e.storage_bytes, 100 + 30);
        assert_eq!(e.ai_credits_monthly, 3000);
        let mut expired = grant;
        expired.ends_at = Some(NOW - Duration::days(1));
        assert_eq!(
            resolve(&plans(), &[], &[expired], NOW).unwrap().plan,
            "free"
        );
    }

    fn lifetime(tier: &str, status: &str) -> LifetimeLicense {
        LifetimeLicense {
            id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            buyer_id: None,
            tier: tier.into(),
            source: "stripe".into(),
            status: status.into(),
            amount_cents: 0,
            credit_cents: 0,
            refunded_cents: 0,
            currency: "usd".into(),
            upgraded_from: None,
            stripe_session_id: None,
            stripe_payment_intent: None,
            note: None,
            granted_by: None,
            activated_at: None,
            ended_at: None,
            end_reason: None,
            created_at: NOW,
        }
    }

    fn lifetime_plans() -> Vec<PlanLimits> {
        let mut all = plans();
        for (name, per_seat, storage) in [
            ("lifetime_solo", false, 5),
            ("lifetime_duo", true, 15),
            ("lifetime_team", true, 50),
        ] {
            let mut p = plan(name, 3000, per_seat);
            p.storage_bytes = storage;
            p.storage_bytes_per_seat = 0;
            all.push(p);
        }
        all
    }

    #[test]
    fn lifetime_licences_stack_up_to_ten_seats() {
        let plans = lifetime_plans();
        let e =
            resolve_with_lifetime(&plans, &[], &[], &[lifetime("solo", "active")], NOW).unwrap();
        assert_eq!(e.plan, "lifetime_solo");
        assert_eq!(e.storage_bytes, 5);
        let e = resolve_with_lifetime(
            &plans,
            &[],
            &[],
            &[
                lifetime("duo", "active"),
                lifetime("duo", "active"),
                lifetime("solo", "refunded"),
            ],
            NOW,
        )
        .unwrap();
        assert_eq!(e.plan, "lifetime_duo");
        assert_eq!(e.seats, 6);
        assert_eq!(e.storage_bytes, 30);
        assert_eq!(
            e.source,
            PlanSource::Lifetime {
                tier: "duo".into(),
                licenses: 2
            }
        );
        let e = resolve_with_lifetime(
            &plans,
            &[],
            &[],
            &[lifetime("team", "active"), lifetime("duo", "active")],
            NOW,
        )
        .unwrap();
        assert_eq!(e.plan, "lifetime_team");
        assert_eq!(e.seats, LIFETIME_MAX_SEATS);
        let none =
            resolve_with_lifetime(&plans, &[], &[], &[lifetime("team", "revoked")], NOW).unwrap();
        assert_eq!(none.plan, "free");
    }

    #[test]
    fn limit_errors_name_the_limit() {
        let e = resolve(&plans(), &[], &[], NOW).unwrap();
        e.check_limit("personal_access_tokens", 1, 1, Some(2))
            .unwrap();
        let error = e
            .check_limit("personal_access_tokens", 2, 1, Some(2))
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::LimitReached);
        e.check_limit("projects", 1_000_000, 1, None).unwrap();
    }
}
