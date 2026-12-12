# Deploying TexInk

This document grows with each work item. It lists every external service TexInk needs and how to configure it.

## Zitadel (identity)

TexInk uses a self-hosted Zitadel v4 instance as its identity provider.

1. Create a project named TexInk. Its project id is the token audience: set `auth.audiences = ["<project id>"]`.
2. In the project, create a role with key `admin`. Users granted this role can open the admin console, provided they signed in with a second factor.
3. Create a web application of type "User Agent" with authentication method PKCE, and redirect URIs for the web app and admin console.
4. In the application's token settings, choose **JWT** as the access token type and enable **User roles inside ID token / access token** and **User info inside access token**. TexInk reads `email`, `email_verified`, `name`, `picture`, `amr` and the `urn:zitadel:iam:org:project:roles` claim from the access token and never calls Zitadel per request.
5. Set `auth.issuer` to the instance URL. TexInk reads `/.well-known/openid-configuration`, caches the signing keys for `auth.jwks_cache_secs`, and refetches them when a token names an unknown key (at most every 30 seconds).

Required settings: `auth.issuer`, `auth.audiences`.
