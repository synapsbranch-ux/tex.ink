//! REST API at `/api/v1`: route handlers, the authenticated-user extractor
//! and the OpenAPI description of every route.

pub mod billing;
pub mod crm;
mod extract;
pub mod finance;
pub mod github;
pub mod history;
pub mod mail;
pub mod notify;
pub mod ops;
pub mod print;
pub mod ratelimit;
pub mod routes;
pub mod support;
pub mod zotero;

use axum::Router;
use axum::extract::FromRef;
use texink_auth::Authenticator;
use texink_db::Db;
use utoipa::OpenApi;

pub use extract::CurrentUser;
pub use ratelimit::{Bucket, RateLimiter};

/// What API handlers need from the server.
#[derive(Clone)]
pub struct ApiContext {
    pub db: Db,
    pub auth: Authenticator,
    pub limits: RateLimiter,
    pub storage: texink_storage::Storage,
    pub collab_tokens: texink_collab::CollabTokens,
    pub synctex: routes::synctex::SynctexCache,
    pub ai: texink_ai::AiService,
    pub client: routes::client_config::ClientConfig,
    /// GitHub sync, when this installation set up the App.
    pub github: Option<github::GitHubService>,
    /// Zotero, when this installation registered an application.
    pub zotero: Option<zotero::ZoteroService>,
    /// Printed copies, when Lulu and Stripe are set up.
    pub print: Option<print::PrintService>,
    /// Paid plans, when Stripe is set up.
    pub billing: Option<billing::BillingService>,
    /// Zitadel management, when a service token is set: one organization
    /// per team.
    pub zitadel: Option<texink_integrations::zitadel::Zitadel>,
    /// DNS-over-HTTPS resolver for domain verification.
    pub dns_resolver_url: String,
    pub mailer: mail::Mailer,
    /// Live events for members' open tabs (`/me/events`).
    pub user_events: notify::UserEvents,
    /// The web app's address, for links in emails and share links.
    pub public_url: String,
    /// The support desk's addresses and inbound email.
    pub support: support::SupportSettings,
    /// Retention offers and lifecycle email switches.
    pub crm: texink_config::CrmConfig,
}

impl FromRef<ApiContext> for Authenticator {
    fn from_ref(ctx: &ApiContext) -> Self {
        ctx.auth.clone()
    }
}

impl FromRef<ApiContext> for RateLimiter {
    fn from_ref(ctx: &ApiContext) -> Self {
        ctx.limits.clone()
    }
}

/// Removes the stored outputs of compiles whose rows were just deleted with
/// their project. A failure only leaves files behind, so it is logged.
pub(crate) async fn delete_outputs(ctx: &ApiContext, compiles: Vec<uuid::Uuid>) {
    for compile in compiles {
        if let Err(error) = ctx.storage.delete_outputs(compile).await {
            tracing::warn!(%compile, %error, "could not delete compile outputs");
        }
    }
}

/// All API routes, relative to `/api/v1`.
pub fn router<S>(ctx: ApiContext) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .merge(routes::client_config::router())
        .merge(routes::collab::router())
        .merge(routes::compile::router())
        .merge(routes::synctex::router())
        .merge(routes::me::router())
        .merge(routes::files::router())
        .merge(routes::imports::router())
        .merge(routes::plans::router())
        .merge(routes::templates::router())
        .merge(routes::projects::router())
        .merge(routes::tokens::router())
        .merge(routes::tex_packages::router())
        .merge(routes::ai::router())
        .merge(routes::agent::router())
        .merge(routes::figures::router())
        .merge(routes::chat::router())
        .merge(routes::support::router())
        .merge(routes::crm::router())
        .merge(routes::ops::router())
        .merge(routes::notifications::router())
        .merge(routes::comments::router())
        .merge(routes::history::router())
        .merge(routes::github::router())
        .merge(routes::zotero::router())
        .merge(routes::print::router())
        .merge(routes::billing::router())
        .merge(routes::lifetime::router())
        .merge(routes::teams::router())
        .merge(routes::institutions::router())
        .merge(routes::sharing::router())
        .with_state(ctx)
}

#[derive(OpenApi)]
#[openapi(
    paths(
        routes::client_config::client_config,
        routes::collab::create_collab_token,
        routes::compile::start_compile,
        routes::compile::latest_compile,
        routes::compile::get_compile,
        routes::compile::stop_compile,
        routes::synctex::forward,
        routes::synctex::inverse,
        routes::me::get_me,
        routes::me::get_entitlements,
        routes::me::get_usage,
        routes::me::get_preferences,
        routes::me::put_preferences,
        routes::me::delete_me,
        routes::plans::list_plans,
        routes::templates::list_templates,
        routes::templates::get_template,
        routes::templates::template_thumbnail,
        routes::templates::template_preview,
        routes::files::list_files,
        routes::files::create_entry,
        routes::files::update_entry,
        routes::files::delete_entry,
        routes::files::entry_content,
        routes::files::start_upload,
        routes::files::confirm_upload,
        routes::files::storage_usage,
        routes::imports::start_zip_import,
        routes::imports::confirm_zip_import,
        routes::imports::download_zip,
        routes::imports::copy_project,
        routes::projects::list_projects,
        routes::projects::create_project,
        routes::projects::get_project,
        routes::projects::update_project,
        routes::projects::delete_project,
        routes::projects::archive_project,
        routes::projects::unarchive_project,
        routes::projects::trash_project,
        routes::projects::restore_project,
        routes::projects::leave_project,
        routes::projects::transfer_project,
        routes::projects::move_project,
        routes::projects::list_workspaces,
        routes::tokens::list_tokens,
        routes::tokens::create_token,
        routes::tokens::revoke_token,
        routes::tex_packages::search_packages,
        routes::tex_packages::providing,
        routes::tex_packages::get_package,
        routes::ai::ai_status,
        routes::ai::quick_action,
        routes::ai::own_key,
        routes::ai::save_own_key,
        routes::ai::set_own_key,
        routes::ai::test_own_key,
        routes::ai::delete_own_key,
        routes::ai::ai_models,
        routes::ai::save_ai_models,
        routes::agent::run_agent,
        routes::figures::generate_figure,
        routes::figures::generate_image,
        routes::notifications::list_notifications,
        routes::notifications::read_notifications,
        routes::notifications::notification_preferences,
        routes::notifications::set_notification_preferences,
        routes::notifications::list_banners,
        routes::notifications::user_events,
        routes::notifications::suggestions_decided,
        routes::support::create_ticket,
        routes::support::my_tickets,
        routes::support::my_ticket,
        routes::support::reply,
        routes::support::inbound,
        routes::support::end_view,
        routes::crm::my_preferences,
        routes::crm::set_my_preferences,
        routes::crm::link_preferences,
        routes::crm::set_link_preferences,
        routes::crm::one_click_unsubscribe,
        routes::crm::nps_status,
        routes::crm::answer_nps,
        routes::crm::retention,
        routes::crm::cancel,
        routes::crm::resume,
        routes::ops::status,
        routes::ops::my_features,
        routes::ops::my_privacy,
        routes::ops::request_export,
        routes::ops::download_export,
        routes::chat::list,
        routes::chat::unread,
        routes::chat::read,
        routes::chat::send,
        routes::chat::edit,
        routes::chat::delete,
        routes::comments::list_members,
        routes::comments::list_threads,
        routes::comments::get_thread,
        routes::comments::create_thread,
        routes::comments::reply,
        routes::comments::update_thread,
        routes::comments::delete_thread,
        routes::comments::edit_comment,
        routes::comments::delete_comment,
        routes::history::list_versions,
        routes::history::label_now,
        routes::history::get_version,
        routes::history::update_version,
        routes::history::version_changes,
        routes::history::version_diff,
        routes::history::restore_version,
        routes::history::download_version,
        routes::history::list_events,
        routes::me::get_dictionary,
        routes::me::add_dictionary_word,
        routes::me::remove_dictionary_word,
        routes::agent::list_conversations,
        routes::agent::get_conversation,
        routes::agent::delete_conversation,
        routes::agent::undo_turn,
        routes::github::get_account,
        routes::github::connect,
        routes::github::callback,
        routes::github::disconnect,
        routes::github::list_repositories,
        routes::github::list_branches,
        routes::github::get_link,
        routes::github::put_link,
        routes::github::delete_link,
        routes::github::status,
        routes::github::diff,
        routes::github::pull,
        routes::github::push,
        routes::github::webhook,
        routes::zotero::zotero_account,
        routes::zotero::zotero_connect,
        routes::zotero::zotero_callback,
        routes::zotero::zotero_disconnect,
        routes::zotero::zotero_libraries,
        routes::zotero::zotero_collections,
        routes::zotero::zotero_link,
        routes::zotero::zotero_put_link,
        routes::zotero::zotero_unlink,
        routes::zotero::zotero_sync,
        routes::zotero::zotero_search,
        routes::zotero::zotero_cite,
        routes::print::print_catalog,
        routes::print::print_quote,
        routes::print::print_cover,
        routes::print::print_order,
        routes::print::print_orders,
        routes::print::print_order_get,
        routes::print::print_cancel,
        routes::billing::stripe_webhook,
        routes::billing::get_billing,
        routes::billing::start_checkout,
        routes::billing::open_portal,
        routes::lifetime::get_offer,
        routes::lifetime::my_licenses,
        routes::lifetime::lifetime_checkout,
        routes::lifetime::refund_license,
        routes::institutions::list_domains,
        routes::institutions::add_domain,
        routes::institutions::verify_domain,
        routes::institutions::set_policy,
        routes::institutions::remove_domain,
        routes::institutions::list_requests,
        routes::institutions::approve_request,
        routes::institutions::deny_request,
        routes::institutions::my_suggestions,
        routes::institutions::join_suggestion,
        routes::institutions::dismiss_suggestion,
        routes::institutions::get_sso,
        routes::institutions::set_sso,
        routes::institutions::remove_sso,
        routes::institutions::discover,
        routes::teams::list_teams,
        routes::teams::create_team,
        routes::teams::get_team,
        routes::teams::update_team,
        routes::teams::invite,
        routes::teams::cancel_invitation,
        routes::teams::change_role,
        routes::teams::remove_member,
        routes::teams::get_usage,
        routes::teams::list_team_projects,
        routes::teams::list_templates,
        routes::teams::list_audit,
        routes::teams::export_audit,
        routes::teams::team_checkout,
        routes::teams::team_portal,
        routes::teams::preview_invitation,
        routes::teams::accept_invitation,
        routes::teams::my_invitations,
        routes::teams::decline_my_invitation,
        routes::teams::accept_my_invitation,
        routes::teams::get_project_team,
        routes::teams::set_project_team,
        routes::print::lulu_webhook,
        routes::sharing::get_sharing,
        routes::sharing::list_sharing_events,
        routes::sharing::invite,
        routes::sharing::resend_invitation,
        routes::sharing::cancel_invitation,
        routes::sharing::change_role,
        routes::sharing::remove_member,
        routes::sharing::enable_link,
        routes::sharing::disable_link,
        routes::sharing::preview_invitation,
        routes::sharing::accept_invitation,
        routes::sharing::my_invitations,
        routes::sharing::accept_my_invitation,
        routes::sharing::decline_invitation,
        routes::sharing::preview_link,
        routes::sharing::join_link,
        routes::sharing::public_project,
        routes::sharing::public_file,
    ),
    components(schemas(
        routes::client_config::ClientConfig,
        routes::collab::CollabToken,
        routes::compile::StartCompile,
        routes::compile::CompileStatus,
        routes::compile::CompileOutputs,
        routes::compile::CompileInfo,
        routes::synctex::ForwardResult,
        routes::synctex::SourcePosition,
        texink_synctex::Rect,
        texink_latex_log::Entry,
        texink_latex_log::Level,
        texink_latex_log::Tool,
        routes::me::Me,
        routes::me::Usage,
        routes::me::DeleteAccount,
        texink_db::preferences::Preferences,
        routes::plans::PlanInfo,
        routes::templates::TemplateInfo,
        routes::templates::TemplateDetail,
        routes::files::FileEntry,
        routes::files::Kind,
        routes::files::NewKind,
        routes::files::CreateEntry,
        routes::files::UpdateEntry,
        routes::files::EntryContent,
        routes::files::StartUpload,
        routes::files::UploadTicket,
        routes::files::PresignedRequestInfo,
        routes::files::StorageUsage,
        routes::imports::StartZipImport,
        routes::imports::ConfirmZipImport,
        routes::imports::CopyProject,
        routes::projects::Project,
        routes::projects::UserRef,
        routes::projects::CompilerName,
        routes::projects::View,
        routes::projects::Sort,
        routes::projects::Order,
        routes::projects::CreateProject,
        routes::projects::UpdateProject,
        routes::projects::TransferProject,
        routes::projects::MoveProject,
        routes::projects::Workspace,
        routes::tokens::TokenInfo,
        routes::tokens::CreateToken,
        routes::tokens::CreatedToken,
        routes::tokens::Scope,
        texink_entitlements::Entitlements,
        texink_entitlements::PlanSource,
        texink_db::tex_packages::TexPackageInfo,
        texink_db::ai::CreditBalance,
        texink_ai::AiStatus,
        texink_ai::Unavailable,
        texink_ai::OwnKey,
        texink_ai::OwnKeyStatus,
        texink_ai::models::ModelSettings,
        texink_ai::models::ModelChoices,
        texink_ai::models::ModelSet,
        texink_ai::models::ModelOption,
        routes::ai::SaveOwnKey,
        routes::ai::SetOwnKey,
        texink_ai::quick::QuickAction,
        texink_ai::quick::QuickRequest,
        texink_ai::figure::FigureRequest,
        routes::figures::FigureResult,
        routes::figures::ImageRequest,
        routes::figures::ImageResult,
        texink_ai::quick::LogError,
        texink_ai::agent::AgentEvent,
        texink_ai::agent::Step,
        texink_db::ai::Conversation,
        texink_db::ai::ChatMessage,
        routes::agent::AgentRequest,
        routes::me::Dictionary,
        routes::me::DictionaryWord,
        routes::agent::ConversationDetail,
        routes::agent::UndoResult,
        texink_ai::agent::Mode,
        texink_db::projects::ProjectMember,
        texink_db::notifications::Notification,
        texink_db::notifications::Kind,
        texink_db::notifications::Pref,
        texink_db::notifications::Banner,
        routes::notifications::NotificationPage,
        routes::notifications::MarkRead,
        routes::notifications::Unread,
        routes::notifications::PrefInput,
        routes::notifications::SuggestionDecisions,
        texink_db::chat::ChatMessage,
        texink_db::chat::ChatUnread,
        routes::chat::ChatPage,
        texink_db::support::MyTicket,
        texink_db::support::SupportMessage,
        routes::support::NewSupportTicket,
        routes::support::SupportReply,
        routes::support::MySupportTickets,
        routes::support::MySupportTicket,
        texink_db::crm::EmailPreferences,
        routes::ops::MyFeatures,
        routes::ops::MyPrivacy,
        texink_db::ops::PrivacyRequest,
        texink_db::ops::Incident,
        texink_db::ops::IncidentUpdate,
        ops::StatusPage,
        ops::StatusComponent,
        ops::StatusDay,
        routes::crm::EmailPreferencesChange,
        routes::crm::LinkPreferences,
        routes::crm::NpsStatus,
        routes::crm::NpsAnswer,
        routes::crm::RetentionOptions,
        routes::crm::CancelRequest,
        routes::chat::ChatInput,
        routes::chat::ChatRead,
        texink_db::comments::Comment,
        texink_db::comments::CommentThread,
        routes::comments::NewCommentThread,
        routes::comments::CommentBody,
        routes::history::VersionInfo,
        routes::history::VersionPage,
        routes::history::Person,
        routes::history::LabelBody,
        routes::history::VersionChanges,
        routes::history::FileChange,
        routes::history::ChangeStatus,
        routes::history::FileDiff,
        routes::history::DiffHunk,
        routes::history::DiffLine,
        routes::history::RestoreBody,
        routes::history::RestoreResult,
        routes::history::EventPage,
        routes::history::ActivityEvent,
        texink_db::history::VersionKind,
        routes::comments::ThreadUpdate,
        routes::github::GitHubAccount,
        routes::github::ConnectBody,
        routes::github::ConnectUrl,
        routes::github::RepositoryInfo,
        routes::github::LinkInfo,
        routes::github::ProjectGitHub,
        routes::github::LinkBody,
        routes::github::SyncStatus,
        routes::github::PullBody,
        routes::github::PushBody,
        github::Change,
        github::ChangeKind,
        github::Direction,
        github::Resolution,
        github::PullResult,
        github::PushResult,
        texink_db::github::LinkState,
        routes::zotero::ZoteroAccount,
        routes::zotero::ZoteroConnectBody,
        routes::zotero::ZoteroConnectUrl,
        routes::zotero::ZoteroLibrary,
        routes::zotero::ZoteroCollection,
        routes::zotero::ZoteroLinkInfo,
        routes::zotero::ProjectZotero,
        routes::zotero::ZoteroLinkBody,
        routes::zotero::ZoteroLinked,
        routes::zotero::ZoteroItem,
        routes::zotero::ZoteroCiteBody,
        routes::zotero::ZoteroCited,
        zotero::SyncResult,
        routes::billing::BillingInfo,
        routes::billing::SubscriptionView,
        routes::billing::CheckoutRequest,
        routes::billing::RedirectUrl,
        routes::lifetime::LifetimeOffer,
        routes::lifetime::LifetimeTierInfo,
        routes::lifetime::LifetimeLicenseView,
        routes::lifetime::MyLifetime,
        routes::lifetime::LifetimeCheckoutRequest,
        texink_entitlements::LifetimeTier,
        routes::institutions::JoinPolicy,
        routes::institutions::DomainView,
        routes::institutions::AddDomain,
        routes::institutions::DomainPolicyBody,
        routes::institutions::JoinRequestView,
        routes::institutions::TeamSuggestion,
        routes::institutions::SuggestionOutcome,
        routes::institutions::SsoInfo,
        routes::institutions::SsoBody,
        routes::institutions::SsoDiscovery,
        routes::teams::TeamRoleName,
        routes::teams::TeamSummary,
        routes::teams::TeamActivity,
        routes::teams::TeamMemberView,
        routes::teams::TeamInvitationView,
        routes::teams::TeamDetail,
        routes::teams::CreateTeam,
        routes::teams::UpdateTeam,
        routes::teams::TeamInviteBody,
        routes::teams::TeamRoleBody,
        routes::teams::TeamInvitationPreview,
        routes::teams::ReceivedTeamInvitation,
        routes::teams::JoinedTeam,
        routes::teams::MemberUsageView,
        routes::teams::TeamUsage,
        routes::teams::TeamProjectView,
        routes::teams::TeamProjects,
        routes::teams::TeamTemplate,
        routes::teams::ProjectTeam,
        routes::teams::ProjectTeamBody,
        routes::teams::TeamCheckoutBody,
        print::PrintCatalog,
        print::PrintChoice,
        print::Binding,
        print::Trim,
        print::CoverTheme,
        print::PrintOptions,
        print::CoverDesign,
        routes::print::QuoteBody,
        routes::print::PrintQuote,
        routes::print::CoverBody,
        routes::print::CoverPreview,
        routes::print::CheckoutStarted,
        routes::print::PrintOrder,
        texink_db::print::OrderStatus,
        texink_integrations::lulu::Address,
        routes::sharing::LinkKind,
        routes::sharing::Member,
        routes::sharing::PendingInvitation,
        routes::sharing::ShareLink,
        routes::sharing::CollaboratorUsage,
        routes::sharing::SharingInfo,
        routes::sharing::InviteBody,
        routes::sharing::RoleBody,
        routes::sharing::InvitationPreview,
        routes::sharing::ReceivedInvitation,
        routes::sharing::LinkPreview,
        routes::sharing::Joined,
        routes::sharing::SharingEvent,
        routes::sharing::PublicProject,
    )),
    modifiers(&BearerAuth)
)]
pub struct ApiDoc;

struct BearerAuth;

impl utoipa::Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}
