# Running your own auth server

The auth server signs you in and records which devices are yours. It never sees a thread. Clients and servers use auth.motile.app unless you run your own:

1. Create a Google OAuth client with the redirect URI `https://<your-address>/auth/google/callback`.
2. Run `motile-auth`, from [the release](https://github.com/motileapp/motile/releases/latest) or built with `docker build .`, with a Postgres database and these variables:

   | Variable | Value |
   | --- | --- |
   | `PUBLIC_URL` | `https://<your-address>` |
   | `DATABASE_URL` | A Postgres connection string |
   | `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | From the Google OAuth client |
   | `PORT` | Optional: the port to listen on, 3000 by default |
   | `WEB_URL` | Optional: your web app's address, which may then start sign-ins |
   | `APNS_KEY`, `APNS_KEY_ID`, `APNS_TEAM_ID` | Optional: an APNs key's .p8 text, its ID and its team, to push to iPhones and iPads |
   | `FCM_SERVICE_ACCOUNT` | Optional: a Firebase service account's JSON, to push to Android phones |

   It answers `/healthz` once it is up.
3. Build the client for it. For the Mac app: `MOTILE_AUTH_URL=https://<your-address> apps/macos/scripts/build-app.sh`. The install command it then shows links servers with your auth server too.
4. Optionally run the web app, built with `docker build -f apps/web/Dockerfile .`, with `AUTH_URL` set to the auth server's address and `PUBLIC_URL` to its own.
