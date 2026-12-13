# Step 01 — Google Cloud setup

## What
- The one-time console work that gives us an OAuth client for a desktop app.

## Why
- Google only issues tokens to registered clients, and the Gmail API must be turned on per project.

## What we want
- A Desktop-type OAuth client id and secret, saved locally and never committed.

## Algorithm

### 1. Project
- Create a Google Cloud project named "Paperplane Dev".

### 2. Enable the API
- In APIs & Services, enable the Gmail API.

### 3. Consent screen
- Configure the Google Auth Platform branding with app name, support email and developer contact.
- Choose the External audience and leave publishing status on Testing.
- Add the four M1 scopes from the module README.

### 4. Test users
- Add every Google account that will sign in during development.
- Testing status allows up to 100 test users.
- In Testing status, refresh tokens expire after 7 days, so expect to sign in again weekly.

### 5. Client
- Create an OAuth client of type "Desktop app".
- Download the JSON, then copy `client_id` and `client_secret` into `google-client.toml`.
- Put that file in the app's config folder, never in the repo.
- Google documents that a desktop client secret cannot stay confidential, so the code treats it as public.

### 6. Going public, later
- A public release with restricted Gmail scopes needs Google verification and a yearly security assessment.
- Until then, users can paste their own client id into the config file.
