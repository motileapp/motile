use motile_protocol::auth_api::{DeviceKind, ServerLink};
use motile_protocol::identity::DeviceKey;
use reqwest::StatusCode;
use serde_json::json;
use sqlx::PgPool;

use super::web::session;
use super::{ANN, Auth, BOB, LINUX};

async fn add(auth: &Auth, client: &DeviceKey, kind: DeviceKind) -> DeviceKey {
    let device = DeviceKey::generate();
    let token = auth.client.create_enroll_token(client).await.unwrap();
    auth.client.enroll_as(&device, &token.token, &LINUX, kind).await.unwrap();
    device
}

async fn add_server(auth: &Auth, client: &DeviceKey) -> DeviceKey {
    add(auth, client, DeviceKind::Server).await
}

fn link(from: &DeviceKey, to: &DeviceKey) -> ServerLink {
    ServerLink { from: from.public(), to: to.public() }
}

fn sorted(mut links: Vec<ServerLink>) -> Vec<ServerLink> {
    links.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    links
}

async fn links_of(auth: &Auth, device: &DeviceKey) -> Vec<ServerLink> {
    auth.client.me(device).await.unwrap().links
}

#[sqlx::test]
async fn a_client_replaces_the_links_every_device_of_the_account_sees(db: PgPool) {
    let auth = Auth::start(db).await;
    let (client, me) = auth.new_client(&ANN).await;
    let (bobs, _) = auth.new_client(&BOB).await;
    let (studio, workshop, attic) =
        (add_server(&auth, &client).await, add_server(&auth, &client).await, add_server(&auth, &client).await);
    assert!(me.links.is_empty());
    assert!(links_of(&auth, &studio).await.is_empty());

    let asked = [link(&studio, &workshop), link(&workshop, &studio), link(&workshop, &attic), link(&studio, &workshop)];
    let kept = auth.client.set_server_links(&client, &asked).await.unwrap();
    let expected = sorted(vec![link(&studio, &workshop), link(&workshop, &studio), link(&workshop, &attic)]);
    assert_eq!(kept, expected);
    assert_eq!(links_of(&auth, &client).await, expected);
    assert_eq!(links_of(&auth, &attic).await, expected);
    assert!(links_of(&auth, &bobs).await.is_empty());

    let kept = auth.client.set_server_links(&client, &[link(&attic, &studio), link(&studio, &workshop)]).await.unwrap();
    assert_eq!(kept, sorted(vec![link(&attic, &studio), link(&studio, &workshop)]));
    assert_eq!(links_of(&auth, &workshop).await, kept);

    assert!(auth.client.set_server_links(&client, &[]).await.unwrap().is_empty());
    assert!(links_of(&auth, &client).await.is_empty());
}

#[sqlx::test]
async fn only_a_client_of_the_account_sets_its_links(db: PgPool) {
    let auth = Auth::start(db).await;
    let (client, _) = auth.new_client(&ANN).await;
    let (bobs, _) = auth.new_client(&BOB).await;
    let (studio, workshop) = (add_server(&auth, &client).await, add_server(&auth, &client).await);
    let gateway = add(&auth, &client, DeviceKind::Gateway).await;
    let links = [link(&studio, &workshop)];
    auth.client.set_server_links(&client, &links).await.unwrap();
    let wanted = [link(&workshop, &studio)];

    let from_server = auth.client.set_server_links(&studio, &wanted).await;
    assert_eq!(from_server.unwrap_err().to_string(), "Servers are linked from a client.");
    let from_gateway = auth.client.set_server_links(&gateway, &wanted).await;
    assert_eq!(from_gateway.unwrap_err().to_string(), "Servers are linked from a client.");
    let from_stranger = auth.client.set_server_links(&DeviceKey::generate(), &wanted).await;
    assert_eq!(from_stranger.unwrap_err().to_string(), "This device isn't linked to an account.");
    let from_bob = auth.client.set_server_links(&bobs, &wanted).await;
    assert_eq!(from_bob.unwrap_err().to_string(), "Only the account's servers are linked.");

    let token = session(&auth, &ANN).await;
    let from_web = auth
        .http
        .put(format!("{}/api/server-links", auth.base))
        .bearer_auth(token)
        .json(&json!({ "links": wanted }))
        .send()
        .await
        .unwrap();
    assert_eq!(from_web.status(), StatusCode::FORBIDDEN);

    assert_eq!(links_of(&auth, &client).await, links);
    assert!(links_of(&auth, &bobs).await.is_empty());
}

#[sqlx::test]
async fn a_link_joins_two_current_servers_of_the_account(db: PgPool) {
    let auth = Auth::start(db).await;
    let (client, _) = auth.new_client(&ANN).await;
    let (bobs, _) = auth.new_client(&BOB).await;
    let (studio, workshop, gone) =
        (add_server(&auth, &client).await, add_server(&auth, &client).await, add_server(&auth, &client).await);
    let gateway = add(&auth, &client, DeviceKind::Gateway).await;
    let bobs_server = add_server(&auth, &bobs).await;
    auth.client.remove_device(&client, &gone.public()).await.unwrap();
    let links = [link(&studio, &workshop)];
    auth.client.set_server_links(&client, &links).await.unwrap();

    let to_itself = auth.client.set_server_links(&client, &[link(&studio, &workshop), link(&studio, &studio)]).await;
    assert_eq!(to_itself.unwrap_err().to_string(), "A server isn't linked to itself.");
    for other in [&bobs_server, &gateway, &client, &gone, &DeviceKey::generate()] {
        for wrong in [link(&studio, other), link(other, &studio)] {
            let refused = auth.client.set_server_links(&client, &[link(&workshop, &studio), wrong]).await;
            assert_eq!(refused.unwrap_err().to_string(), "Only the account's servers are linked.");
        }
    }

    assert_eq!(links_of(&auth, &client).await, links);
    assert!(links_of(&auth, &bobs).await.is_empty());
}

#[sqlx::test]
async fn links_go_with_a_server_that_leaves_the_account(db: PgPool) {
    let auth = Auth::start(db).await;
    let (client, _) = auth.new_client(&ANN).await;
    let (bobs, _) = auth.new_client(&BOB).await;
    let servers = [
        add_server(&auth, &client).await,
        add_server(&auth, &client).await,
        add_server(&auth, &client).await,
        add_server(&auth, &client).await,
        add_server(&auth, &client).await,
    ];
    let [removed, deleted, itself, moved, kept] = &servers;
    let all: Vec<ServerLink> = servers
        .iter()
        .flat_map(|from| servers.iter().filter(move |to| to.public() != from.public()).map(move |to| link(from, to)))
        .collect();
    auth.client.set_server_links(&client, &all).await.unwrap();
    let remaining = |left: &[&DeviceKey]| {
        let left: Vec<String> = left.iter().map(|server| server.public()).collect();
        sorted(all.iter().filter(|link| left.contains(&link.from) && left.contains(&link.to)).cloned().collect())
    };

    let token = auth.client.create_enroll_token(&client).await.unwrap();
    auth.client.enroll(kept, &token.token, &LINUX).await.unwrap();
    assert_eq!(links_of(&auth, &client).await, sorted(all.clone()));

    auth.client.remove_device(&client, &removed.public()).await.unwrap();
    assert_eq!(links_of(&auth, &client).await, remaining(&[deleted, itself, moved, kept]));
    auth.client.delete_server_completely(&client, &deleted.public()).await.unwrap();
    assert_eq!(links_of(&auth, &client).await, remaining(&[itself, moved, kept]));
    auth.client.remove_device(itself, "self").await.unwrap();
    assert_eq!(links_of(&auth, &client).await, remaining(&[moved, kept]));

    let token = auth.client.create_enroll_token(&bobs).await.unwrap();
    auth.client.enroll(moved, &token.token, &LINUX).await.unwrap();
    assert!(links_of(&auth, &client).await.is_empty());
    assert!(links_of(&auth, &bobs).await.is_empty());
}
