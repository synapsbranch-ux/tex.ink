-- Customer relations: email consent, automatic lifecycle emails, saved
-- customer segments, email campaigns, a health score per customer, NPS
-- answers and the reasons people give when they cancel.

-- What each person agreed to receive. Rows are made on first need.
CREATE TABLE email_preferences (
    user_id            uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- Product news and offers (marketing): only with explicit consent.
    product_news       boolean NOT NULL DEFAULT false,
    -- When consent was last given or taken back.
    product_news_at    timestamptz,
    -- Getting-started tips after sign-up.
    tips               boolean NOT NULL DEFAULT true,
    -- In every email's unsubscribe link; it can only change these choices.
    unsubscribe_token  text NOT NULL UNIQUE,
    updated_at         timestamptz NOT NULL DEFAULT now()
);

-- The automatic emails, editable from the console.
CREATE TABLE lifecycle_templates (
    kind        text PRIMARY KEY CHECK (kind IN (
                    'welcome', 'getting_started', 'trial_ending',
                    'payment_failed', 'canceled', 'winback')),
    enabled     boolean NOT NULL DEFAULT true,
    subject     text NOT NULL,
    -- Paragraphs separated by blank lines; {name} is the person's name.
    body        text NOT NULL,
    button      text NOT NULL,
    -- Where the button leads, a path in the app.
    path        text NOT NULL,
    updated_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

INSERT INTO lifecycle_templates (kind, subject, body, button, path) VALUES
('welcome', 'Welcome to TexInk',
 E'Hi {name},\n\nThanks for joining TexInk. Start from a template or upload a LaTeX project, and press Compile: the PDF appears next to your source.\n\nInvite co-authors from the Share button, and ask the assistant when LaTeX gets in your way.',
 'Open TexInk', '/projects'),
('getting_started', 'Your first PDF is two clicks away',
 E'Hi {name},\n\nYou signed up a few days ago but have not compiled a document yet. The quickest start: pick a template (thesis, article, CV, slides), then press Compile.\n\nStuck on something? Reply to this email or use the Help button, we read every message.',
 'Pick a template', '/projects?template=article'),
('trial_ending', 'Your trial ends in a few days',
 E'Hi {name},\n\nYour TexInk trial ends soon. Your plan continues with the card on file; you can change plan or cancel any time from your account.\n\nYour projects stay yours whatever you decide.',
 'See your plan', '/account/plan'),
('payment_failed', 'Your payment did not go through',
 E'Hi {name},\n\nWe could not take the last payment for your TexInk plan. Please update your card so your plan carries on; we will try again in the meantime.\n\nYour projects are safe either way.',
 'Update payment', '/account/plan'),
('canceled', 'Your TexInk plan is canceled',
 E'Hi {name},\n\nYour paid plan has ended and your workspace is now on the Free plan. All your projects are still here.\n\nIf something did not work for you, reply to this email: we would really like to know.',
 'Open TexInk', '/projects'),
('winback', 'A lot has changed in TexInk',
 E'Hi {name},\n\nIt has been a month since your plan ended. Since then we have shipped improvements to compiling, the assistant and collaboration.\n\nYour projects are where you left them, if you want to pick them up again.',
 'Come back to TexInk', '/account/plan');

-- One row per email sent, so none goes twice. `ref` tells repeatable
-- kinds apart (a subscription, an invoice).
CREATE TABLE lifecycle_sends (
    user_id  uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind     text NOT NULL,
    ref      text NOT NULL DEFAULT '',
    sent_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, kind, ref)
);
CREATE INDEX lifecycle_sends_kind ON lifecycle_sends (kind, sent_at);

-- Saved customer filters.
CREATE TABLE segments (
    id          uuid PRIMARY KEY,
    name        text NOT NULL,
    filter      jsonb NOT NULL DEFAULT '{}',
    created_by  uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- One email to the consenting people of a segment.
CREATE TABLE campaigns (
    id           uuid PRIMARY KEY,
    name         text NOT NULL,
    subject      text NOT NULL,
    body         text NOT NULL,
    button       text NOT NULL DEFAULT '',
    path         text NOT NULL DEFAULT '',
    segment_id   uuid REFERENCES segments (id) ON DELETE SET NULL,
    -- The filter used, kept as it was when the campaign was sent.
    filter       jsonb NOT NULL DEFAULT '{}',
    status       text NOT NULL DEFAULT 'draft'
                 CHECK (status IN ('draft', 'sending', 'sent', 'canceled')),
    recipients   integer NOT NULL DEFAULT 0,
    created_by   uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    started_at   timestamptz,
    finished_at  timestamptz
);

CREATE TABLE campaign_sends (
    campaign_id  uuid NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    user_id      uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- skipped: consent was taken back before the send.
    state        text NOT NULL DEFAULT 'queued'
                 CHECK (state IN ('queued', 'sent', 'failed', 'skipped')),
    error        text,
    sent_at      timestamptz,
    PRIMARY KEY (campaign_id, user_id)
);
CREATE INDEX campaign_sends_queued ON campaign_sends (state) WHERE state = 'queued';
CREATE INDEX campaign_sends_user ON campaign_sends (user_id);

-- A score from 0 to 100 per customer, refreshed every hour.
CREATE TABLE customer_health (
    user_id      uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    score        smallint NOT NULL CHECK (score BETWEEN 0 AND 100),
    -- good (70 and up), watch (40 to 69), risk (below 40).
    level        text NOT NULL CHECK (level IN ('good', 'watch', 'risk')),
    -- [{factor, points}] explaining the score.
    factors      jsonb NOT NULL DEFAULT '[]',
    computed_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX customer_health_level ON customer_health (level, score);

CREATE TABLE nps_responses (
    id          uuid PRIMARY KEY,
    user_id     uuid REFERENCES users (id) ON DELETE SET NULL,
    score       smallint NOT NULL CHECK (score BETWEEN 0 AND 10),
    comment     text,
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX nps_responses_created ON nps_responses (created_at DESC);
CREATE INDEX nps_responses_user ON nps_responses (user_id, created_at DESC);

-- When each person was last asked, so the survey stays rare.
CREATE TABLE nps_prompts (
    user_id        uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    last_asked_at  timestamptz NOT NULL DEFAULT now()
);

-- Why people cancel, asked in the app before the cancellation.
CREATE TABLE cancel_feedback (
    id               uuid PRIMARY KEY,
    user_id          uuid REFERENCES users (id) ON DELETE SET NULL,
    workspace_id     uuid REFERENCES workspaces (id) ON DELETE SET NULL,
    subscription_id  text,
    reason           text NOT NULL CHECK (reason IN (
                         'too_expensive', 'missing_feature', 'switched',
                         'not_using', 'finished', 'technical', 'other')),
    detail           text,
    -- What we offered to keep them, and what they chose.
    offer            text NOT NULL DEFAULT 'none' CHECK (offer IN ('none', 'pause', 'discount')),
    outcome          text NOT NULL CHECK (outcome IN ('canceled', 'paused', 'discounted', 'kept')),
    created_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX cancel_feedback_created ON cancel_feedback (created_at DESC);
CREATE INDEX cancel_feedback_user ON cancel_feedback (user_id, created_at DESC);

-- What a support conversation is about; `feature` ones are the list of
-- feature requests.
ALTER TABLE support_tickets
    ADD COLUMN category text NOT NULL DEFAULT 'question'
    CHECK (category IN ('question', 'bug', 'feature', 'billing'));
CREATE INDEX support_tickets_category ON support_tickets (category, created_at DESC);
