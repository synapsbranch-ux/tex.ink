//! Printed copies (P1): the catalog, quotes, cover previews, orders paid
//! with Stripe Checkout, cancelling, and the Stripe and Lulu webhooks.
//!
//! Prices are always computed on the server from Lulu's own quote; the
//! order is placed against the PDF the project compiled last, copied so
//! later compiles do not change what is printed.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::compiles::{CompileState, ManifestEntry};
use texink_db::files::EntryKind;
use texink_db::print::{NewOrder, Order, OrderStatus};
use texink_db::projects::MemberProject;
use texink_integrations::lulu::Address;
use texink_storage::{BlobHash, OutputKind};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::print::{
    self as printing, CoverDesign, CoverImage, PrintCatalog, PrintOptions, Product, cancellable,
    catalog, check_address, cover_image_dpi, cover_tex, first_page_size, image_size, map_lulu,
    matching_trim, price_cents, product, service,
};
use crate::ratelimit::Bucket;
use crate::routes::compile::{output_url, paths, queue_preview};
use crate::routes::figures::wait;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

const COVER_FILE: &str = "texink-cover.tex";

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/print/catalog", get(print_catalog))
        .route("/projects/{id}/print/quote", post(print_quote))
        .route("/projects/{id}/print/cover", post(print_cover))
        .route("/projects/{id}/print/orders", post(print_order))
        .route("/me/print/orders", get(print_orders))
        .route("/me/print/orders/{order}", get(print_order_get))
        .route("/me/print/orders/{order}/cancel", post(print_cancel))
        .route("/integrations/stripe/webhook", post(stripe_webhook))
        .route("/integrations/lulu/webhook", post(lulu_webhook))
}

/// What can be printed.
#[utoipa::path(get, path = "/api/v1/print/catalog", tag = "print", security(("bearer" = [])),
    responses((status = 200, body = PrintCatalog)))]
pub async fn print_catalog(
    State(ctx): State<ApiContext>,
    CurrentUser(_): CurrentUser,
) -> Json<PrintCatalog> {
    let currency = ctx
        .print
        .as_ref()
        .map_or("usd", |p| p.currency.as_str())
        .to_owned();
    Json(catalog(ctx.print.is_some(), &currency))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct QuoteBody {
    pub options: PrintOptions,
    pub address: Address,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrintQuote {
    /// Pages of the compiled PDF.
    pub pages: u32,
    /// Size of its first page, in points.
    pub page_width: f64,
    pub page_height: f64,
    /// The catalog size that matches the PDF's pages, if any.
    pub pdf_trim: Option<String>,
    pub pod_package_id: String,
    pub currency: String,
    /// In cents: printing and binding, shipping, tax, TexInk's service,
    /// and the total charged.
    pub printing: i64,
    pub shipping: i64,
    pub tax: i64,
    pub service: i64,
    pub total: i64,
}

/// The PDF to print: the latest compile's, with its page count.
struct Interior {
    pages: u32,
    pdf: Bytes,
}

async fn interior(ctx: &ApiContext, project: Uuid) -> Result<Interior, ApiError> {
    let Some(compile) = ctx.db.compiles().latest_pdf(project).await? else {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "compile the project first: the printed copy is the latest PDF",
        ));
    };
    let info = ctx.db.compiles().by_id(compile).await?;
    let pdf = ctx
        .storage
        .get_output(compile, OutputKind::Pdf)
        .await
        .map_err(ApiError::internal)?;
    let pages = info.pages.unwrap_or(0).max(0) as u32;
    if pages == 0 {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the latest PDF has no pages; compile again",
        ));
    }
    Ok(Interior { pages, pdf })
}

struct Priced {
    product: Product,
    interior: Interior,
    quote: PrintQuote,
    cost_cents: i64,
}

async fn priced(
    ctx: &ApiContext,
    project: Uuid,
    options: &PrintOptions,
    address: &Address,
) -> Result<Priced, ApiError> {
    let p = service(ctx)?;
    let product = product(options)?;
    check_address(address)?;
    let interior = interior(ctx, project).await?;
    let b = product.binding;
    if interior.pages < b.min_pages || interior.pages > b.max_pages {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!(
                "a {} needs {} to {} pages; this PDF has {}",
                b.label.to_lowercase(),
                b.min_pages,
                b.max_pages,
                interior.pages
            ),
        ));
    }
    let (page_width, page_height) = first_page_size(&interior.pdf).unwrap_or((0.0, 0.0));
    let cost = p
        .lulu
        .cost(
            &product.pod_package_id,
            interior.pages,
            options.quantity,
            address,
            &options.shipping,
        )
        .await
        .map_err(map_lulu)?;
    let (cost_cents, total) = price_cents(cost.total_incl_tax, p.markup_percent);
    let cents = |v: f64| (v * 100.0).round() as i64;
    let (printing, shipping, tax) = (
        cents(cost.items_excl_tax),
        cents(cost.shipping_excl_tax),
        cents(cost.tax),
    );
    let quote = PrintQuote {
        pages: interior.pages,
        page_width,
        page_height,
        pdf_trim: matching_trim(page_width, page_height).map(|t| t.id.to_owned()),
        pod_package_id: product.pod_package_id.clone(),
        currency: p.currency.clone(),
        printing,
        shipping,
        tax,
        service: (total - printing - shipping - tax).max(0),
        total,
    };
    Ok(Priced {
        product,
        interior,
        quote,
        cost_cents,
    })
}

async fn reader(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    id: Uuid,
) -> Result<MemberProject, ApiError> {
    principal.require_write()?;
    let project = member_project(ctx, id, principal.user_id()).await?;
    service(ctx)?;
    ctx.limits
        .check(Bucket::Chat, &principal.user_id().to_string())?;
    Ok(project)
}

/// Prices printing and delivering the project's latest PDF.
#[utoipa::path(post, path = "/api/v1/projects/{id}/print/quote", tag = "print", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = QuoteBody,
    responses((status = 200, body = PrintQuote), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn print_quote(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<QuoteBody>,
) -> Result<Json<PrintQuote>, ApiError> {
    reader(&ctx, &principal, id).await?;
    Ok(Json(
        priced(&ctx, id, &body.options, &body.address).await?.quote,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CoverBody {
    pub options: PrintOptions,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CoverPreview {
    /// The cover PDF (back, spine, front), short-lived.
    pub pdf_url: String,
    /// Sheet size in points.
    pub width: f64,
    pub height: f64,
    pub pages: u32,
    /// The resolution the cover picture prints at, when there is one.
    /// Below 150 the print looks soft; 300 is ideal.
    pub image_dpi: Option<u32>,
}

/// Largest picture a cover takes.
const MAX_COVER_IMAGE: i64 = 50 * 1024 * 1024;

/// The project's picture chosen for the cover, ready for the cover's
/// compile.
async fn cover_picture(
    ctx: &ApiContext,
    project: Uuid,
    path: &str,
) -> Result<(ManifestEntry, CoverImage), ApiError> {
    let not_found = || {
        ApiError::new(
            ErrorCode::BadRequest,
            format!("the cover picture {path} is not in this project"),
        )
    };
    let entries = ctx.db.files().list(project).await?;
    let paths = paths(&entries);
    let entry = entries
        .iter()
        .find(|e| e.kind == EntryKind::File && paths.get(&e.id).is_some_and(|p| p == path))
        .ok_or_else(not_found)?;
    let hash = entry.blob_sha256.clone().ok_or_else(not_found)?;
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let wrong = || {
        ApiError::new(
            ErrorCode::BadRequest,
            "the cover picture must be a PNG or JPEG image",
        )
    };
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        return Err(wrong());
    }
    if entry.size > MAX_COVER_IMAGE {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the cover picture is larger than 50 MB",
        ));
    }
    let data = ctx
        .storage
        .get(&BlobHash::parse(&hash).map_err(ApiError::internal)?)
        .await
        .map_err(ApiError::internal)?;
    let (width, height) = image_size(&data).ok_or_else(wrong)?;
    let file = format!("cover-image.{ext}");
    Ok((
        ManifestEntry {
            path: file.clone(),
            hash,
            size: entry.size,
        },
        CoverImage {
            file,
            width,
            height,
        },
    ))
}

/// Draws the cover in the compile sandbox at the printer's exact size.
async fn draw_cover(
    ctx: &ApiContext,
    project: &MemberProject,
    user: Uuid,
    product: &Product,
    design: &CoverDesign,
    pages: u32,
) -> Result<(Uuid, f64, f64, Option<u32>), ApiError> {
    let p = service(ctx)?;
    let (width, height) = p
        .lulu
        .cover_dimensions(&product.pod_package_id, pages)
        .await
        .map_err(map_lulu)?;
    let picture = match design.image.as_deref().map(str::trim) {
        Some(path) if !path.is_empty() => Some(cover_picture(ctx, project.id, path).await?),
        _ => None,
    };
    let tex = cover_tex(
        product,
        design,
        pages,
        width,
        height,
        picture.as_ref().map(|(_, image)| image),
    );
    let extra: Vec<ManifestEntry> = picture.iter().map(|(entry, _)| entry.clone()).collect();
    let dpi = picture
        .as_ref()
        .map(|(_, image)| cover_image_dpi(product, design, image));
    let compile = queue_preview(ctx, project, user, COVER_FILE, &tex, &extra).await?;
    let compile = wait(ctx, project.id, compile).await?;
    let built = compile.state == CompileState::Succeeded
        && compile
            .produced
            .as_ref()
            .is_some_and(|p| p.get("pdf").is_some_and(|v| !v.is_null()));
    if !built {
        tracing::warn!(detail = ?compile.detail, "cover did not build");
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "the cover could not be drawn; try another title",
        ));
    }
    Ok((compile.id, width, height, dpi))
}

/// A preview of the cover for these options.
#[utoipa::path(post, path = "/api/v1/projects/{id}/print/cover", tag = "print", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = CoverBody,
    responses((status = 200, body = CoverPreview)))]
pub async fn print_cover(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<CoverBody>,
) -> Result<Json<CoverPreview>, ApiError> {
    let project = reader(&ctx, &principal, id).await?;
    let product = product(&body.options)?;
    let pages = interior(&ctx, id).await?.pages;
    let (compile, width, height, image_dpi) = draw_cover(
        &ctx,
        &project,
        principal.user_id(),
        &product,
        &body.options.cover,
        pages,
    )
    .await?;
    Ok(Json(CoverPreview {
        pdf_url: output_url(&ctx, compile, OutputKind::Pdf).await?,
        width,
        height,
        pages,
        image_dpi,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CheckoutStarted {
    pub order: PrintOrder,
    /// Stripe's payment page.
    pub checkout_url: String,
}

/// Places an order and opens Stripe Checkout to pay for it.
#[utoipa::path(post, path = "/api/v1/projects/{id}/print/orders", tag = "print", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = QuoteBody,
    responses((status = 200, body = CheckoutStarted), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn print_order(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<QuoteBody>,
) -> Result<Json<CheckoutStarted>, ApiError> {
    let project = reader(&ctx, &principal, id).await?;
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "order prints from the web app",
        ));
    }
    let p = service(&ctx)?;
    let priced = priced(&ctx, id, &body.options, &body.address).await?;
    let (cover_compile, _, _, _) = draw_cover(
        &ctx,
        &project,
        principal.user_id(),
        &priced.product,
        &body.options.cover,
        priced.interior.pages,
    )
    .await?;
    // Keep both files as blobs: compile outputs expire, orders must not.
    let cover_pdf = ctx
        .storage
        .get_output(cover_compile, OutputKind::Pdf)
        .await
        .map_err(ApiError::internal)?;
    let mut hashes = Vec::new();
    for data in [priced.interior.pdf.clone(), cover_pdf] {
        let size = data.len() as i64;
        let hash = ctx.storage.put(data).await.map_err(ApiError::internal)?;
        ctx.db.files().register_orphan(hash.as_str(), size).await?;
        hashes.push(hash);
    }
    let order_id = texink_contracts::new_id();
    let title = body.options.cover.title.trim().to_owned();
    let options = serde_json::to_value(&body.options).map_err(ApiError::internal)?;
    let address = serde_json::to_value(&body.address).map_err(ApiError::internal)?;
    ctx.db
        .print_orders()
        .create(NewOrder {
            id: order_id,
            user_id: principal.user_id(),
            project_id: id,
            title: &title,
            options: &options,
            pod_package_id: &priced.product.pod_package_id,
            page_count: priced.interior.pages as i32,
            quantity: body.options.quantity as i32,
            shipping_level: &body.options.shipping,
            address: &address,
            currency: &p.currency,
            cost_cents: priced.cost_cents,
            price_cents: priced.quote.total,
            interior_sha256: hashes[0].as_str(),
            cover_sha256: hashes[1].as_str(),
        })
        .await?;
    let reference = order_id.to_string();
    let description = format!(
        "{} × {}, {} pages, {}",
        body.options.quantity,
        priced.product.binding.label,
        priced.interior.pages,
        priced.product.trim.label
    );
    let name = format!("Printed copies of “{title}”");
    let success = format!("{}/account/orders?order={order_id}&paid=1", p.public_url);
    let cancel = format!("{}/project/{id}?print=1", p.public_url);
    let session = p
        .stripe
        .create_checkout(&texink_billing::Checkout {
            amount: priced.quote.total,
            currency: &p.currency,
            name: &name,
            description: &description,
            success_url: &success,
            cancel_url: &cancel,
            customer_email: Some(principal.user.email.as_str()).filter(|e| !e.is_empty()),
            reference: &reference,
            metadata: &[("texink_kind", "print_order"), ("order_id", &reference)],
        })
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "Stripe checkout failed");
            ApiError::new(
                ErrorCode::Unavailable,
                "payment could not be started; try again",
            )
        })?;
    ctx.db
        .print_orders()
        .set_session(order_id, &session.id)
        .await?;
    let order = own_order(&ctx, principal.user_id(), order_id).await?;
    Ok(Json(CheckoutStarted {
        order: order_view(&ctx, order).await,
        checkout_url: session.url.unwrap_or_default(),
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrintOrder {
    pub id: Uuid,
    pub project_id: Option<Uuid>,
    pub title: String,
    pub options: serde_json::Value,
    pub page_count: i32,
    pub quantity: i32,
    pub shipping_level: String,
    pub address: serde_json::Value,
    pub currency: String,
    /// Charged, in cents.
    pub price: i64,
    pub status: OrderStatus,
    pub status_message: Option<String>,
    /// The printer's own status word.
    pub printer_status: Option<String>,
    pub tracking_urls: Vec<String>,
    pub carrier: Option<String>,
    pub arrival_min: Option<String>,
    pub arrival_max: Option<String>,
    /// The order can still be canceled (and refunded when paid).
    pub can_cancel: bool,
    /// The cover as printed, short-lived.
    pub cover_url: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub paid_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

fn can_cancel(order: &Order) -> bool {
    match order.status {
        OrderStatus::PendingPayment | OrderStatus::Paid => true,
        OrderStatus::Failed => order.lulu_job_id.is_none(),
        OrderStatus::Submitted => cancellable(order.lulu_status.as_deref()),
        _ => false,
    }
}

async fn order_view(ctx: &ApiContext, order: Order) -> PrintOrder {
    let cover_url = match BlobHash::parse(&order.cover_sha256) {
        Ok(hash) => ctx
            .storage
            .presign_get(&hash, std::time::Duration::from_secs(3600))
            .await
            .ok(),
        Err(_) => None,
    };
    PrintOrder {
        can_cancel: can_cancel(&order),
        id: order.id,
        project_id: order.project_id,
        title: order.title,
        options: order.options,
        page_count: order.page_count,
        quantity: order.quantity,
        shipping_level: order.shipping_level,
        address: order.address,
        currency: order.currency,
        price: order.price_cents,
        status: order.status,
        status_message: order.status_message,
        printer_status: order.lulu_status,
        tracking_urls: order.tracking_urls,
        carrier: order.carrier,
        arrival_min: order.arrival_min,
        arrival_max: order.arrival_max,
        cover_url,
        paid_at: order.paid_at,
        created_at: order.created_at,
    }
}

async fn own_order(ctx: &ApiContext, user: Uuid, id: Uuid) -> Result<Order, ApiError> {
    match ctx.db.print_orders().get(id).await? {
        Some(order) if order.user_id == user => Ok(order),
        _ => Err(ApiError::not_found("order")),
    }
}

/// The person's print orders, newest first.
#[utoipa::path(get, path = "/api/v1/me/print/orders", tag = "print", security(("bearer" = [])),
    responses((status = 200, body = Vec<PrintOrder>)))]
pub async fn print_orders(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<PrintOrder>>, ApiError> {
    let orders = ctx.db.print_orders().list(principal.user_id(), 100).await?;
    let mut out = Vec::with_capacity(orders.len());
    for order in orders {
        out.push(order_view(&ctx, order).await);
    }
    Ok(Json(out))
}

/// One of the person's print orders.
#[utoipa::path(get, path = "/api/v1/me/print/orders/{order}", tag = "print", security(("bearer" = [])),
    params(("order" = Uuid, Path)),
    responses((status = 200, body = PrintOrder), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn print_order_get(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(order): Path<Uuid>,
) -> Result<Json<PrintOrder>, ApiError> {
    let order = own_order(&ctx, principal.user_id(), order).await?;
    Ok(Json(order_view(&ctx, order).await))
}

/// Cancels an order: before payment, or before production (refunded).
#[utoipa::path(post, path = "/api/v1/me/print/orders/{order}/cancel", tag = "print", security(("bearer" = [])),
    params(("order" = Uuid, Path)),
    responses((status = 200, body = PrintOrder), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn print_cancel(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(order): Path<Uuid>,
) -> Result<Json<PrintOrder>, ApiError> {
    principal.require_write()?;
    let p = service(&ctx)?;
    let order = own_order(&ctx, principal.user_id(), order).await?;
    let too_late = || {
        ApiError::new(
            ErrorCode::Conflict,
            "this order can no longer be canceled: it is being printed",
        )
    };
    match order.status {
        OrderStatus::PendingPayment => {
            if let Some(session) = order.stripe_session_id.as_deref()
                && let Err(error) = p.stripe.expire_checkout(session).await
            {
                tracing::info!(%error, "Stripe session not expired");
            }
            ctx.db
                .print_orders()
                .transition(
                    order.id,
                    &[OrderStatus::PendingPayment],
                    OrderStatus::Canceled,
                    Some("Canceled before payment."),
                )
                .await?;
        }
        OrderStatus::Paid | OrderStatus::Failed if order.lulu_job_id.is_none() => {
            printing::refund(&ctx, &order, "Canceled. You were refunded in full.").await?;
        }
        OrderStatus::Submitted if cancellable(order.lulu_status.as_deref()) => {
            let job = order.lulu_job_id.ok_or_else(too_late)?;
            p.lulu.cancel(job).await.map_err(|e| {
                if e.status().is_some_and(|s| (400..500).contains(&s)) {
                    too_late()
                } else {
                    map_lulu(e)
                }
            })?;
            ctx.db
                .print_orders()
                .record_job(
                    order.id,
                    texink_db::print::JobState {
                        lulu_status: "CANCELED",
                        status: OrderStatus::Submitted,
                        message: None,
                        tracking_urls: &[],
                        carrier: None,
                        arrival_min: None,
                        arrival_max: None,
                    },
                )
                .await?;
            printing::refund(&ctx, &order, "Canceled. You were refunded in full.").await?;
        }
        _ => return Err(too_late()),
    }
    let order = own_order(&ctx, principal.user_id(), order.id).await?;
    Ok(Json(order_view(&ctx, order).await))
}

/// Stripe's webhook: payments of print orders (signed, processed once).
#[utoipa::path(post, path = "/api/v1/integrations/stripe/webhook", tag = "print",
    responses((status = 200), (status = 400)))]
pub async fn stripe_webhook(
    State(ctx): State<ApiContext>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let Some(p) = ctx.print.as_ref() else {
        return StatusCode::NOT_FOUND;
    };
    let signature = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let Some(event) = texink_billing::verify_webhook(&p.webhook_secret, &body, signature, now)
    else {
        return StatusCode::BAD_REQUEST;
    };
    match ctx.db.github().first_delivery("stripe", &event.id).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::OK,
        Err(error) => {
            tracing::warn!(%error, "Stripe delivery not recorded");
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
    }
    let object = &event.data.object;
    if object["metadata"]["texink_kind"] != "print_order" {
        return StatusCode::OK;
    }
    let session = object["id"].as_str().unwrap_or_default();
    let outcome = match event.kind.as_str() {
        "checkout.session.completed" | "checkout.session.async_payment_succeeded"
            if object["payment_status"] == "paid" =>
        {
            let intent = object["payment_intent"].as_str().unwrap_or_default();
            match ctx.db.print_orders().mark_paid(session, intent).await {
                Ok(Some(order)) => {
                    // The printer may be down: the poll job retries.
                    if let Err(error) = printing::submit(&ctx, &order).await {
                        tracing::warn!(order = %order.id, ?error, "print order not sent yet");
                    }
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            }
        }
        "checkout.session.expired" => match ctx.db.print_orders().get_by_session(session).await {
            Ok(Some(order)) => ctx
                .db
                .print_orders()
                .transition(
                    order.id,
                    &[OrderStatus::PendingPayment],
                    OrderStatus::Canceled,
                    Some("Payment was not completed."),
                )
                .await
                .map(|_| ()),
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        },
        _ => Ok(()),
    };
    match outcome {
        Ok(()) => StatusCode::OK,
        Err(error) => {
            tracing::warn!(%error, "Stripe webhook failed");
            // Let Stripe retry.
            let _ = ctx.db.github().forget_delivery("stripe", &event.id).await;
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Lulu's webhook: print job status changes (signed, processed once).
#[utoipa::path(post, path = "/api/v1/integrations/lulu/webhook", tag = "print",
    responses((status = 200), (status = 400)))]
pub async fn lulu_webhook(
    State(ctx): State<ApiContext>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let Some(p) = ctx.print.as_ref() else {
        return StatusCode::NOT_FOUND;
    };
    let signature = headers
        .get("lulu-hmac-sha256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let Some(job) = p.lulu.webhook(&body, signature) else {
        return StatusCode::BAD_REQUEST;
    };
    let delivery = format!(
        "{}:{}:{}",
        job.id,
        job.status,
        texink_integrations::lulu::digest(&body)
    );
    match ctx.db.github().first_delivery("lulu", &delivery).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::OK,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR,
    }
    let order = match ctx.db.print_orders().by_lulu(job.id).await {
        Ok(Some(order)) => order,
        Ok(None) => return StatusCode::OK,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR,
    };
    match printing::record(&ctx, &order, &job).await {
        Ok(()) => StatusCode::OK,
        Err(error) => {
            tracing::warn!(%error, "Lulu webhook failed");
            let _ = ctx.db.github().forget_delivery("lulu", &delivery).await;
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}
