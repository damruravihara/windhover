use super::*;

fn setup() -> (Database, String) {
    let db = Database::open_in_memory().unwrap();
    let account = db
        .add_account(&AddAccountInput {
            label: "Test".into(),
            owner_name: "Me".into(),
            email: "me@example.test".into(),
            username: "me".into(),
            password: String::new(),
            imap_host: "localhost".into(),
            imap_port: 993,
            smtp_host: "localhost".into(),
            smtp_port: 587,
        })
        .unwrap()
        .id;
    (db, account)
}

fn request(account: &str, id: Option<&str>, body: &str) -> SaveDraftRequest {
    SaveDraftRequest {
        id: id.map(str::to_string),
        account_id: account.into(),
        content: DraftContent {
            to: "mira@example.test, half-typ".into(),
            subject: "Plan".into(),
            body: body.into(),
            mode: "new".into(),
            ..DraftContent::default()
        },
        attachments: None,
    }
}

fn file(name: &str) -> OutgoingAttachment {
    OutgoingAttachment {
        name: name.into(),
        mime: "text/plain".into(),
        size: 2,
        data_base64: "aGk=".into(),
    }
}

fn found(db: &Database, account: &str, query: &str) -> usize {
    db.search_messages(&SearchRequest {
        account_id: account.into(),
        query: query.into(),
        limit: None,
    })
    .unwrap()
    .len()
}

#[test]
fn a_draft_keeps_exactly_what_was_typed_and_stays_searchable() {
    let (mut db, account) = setup();
    let mut first = request(&account, None, "apples");
    first.attachments = Some(vec![file("a.txt")]);
    let id = db.save_draft(&first).unwrap();
    assert_eq!(
        db.save_draft(&request(&account, Some(&id), "pears"))
            .unwrap(),
        id
    );
    let draft = db.load_draft(&id).unwrap();
    assert_eq!(draft.to, "mira@example.test, half-typ");
    assert_eq!(draft.body, "pears");
    assert_eq!(draft.attachments.len(), 1, "typing must not drop the files");
    assert!(draft.written_here);
    assert_eq!(found(&db, &account, "apples"), 0);
    assert_eq!(found(&db, &account, "pears"), 1);
    assert_eq!(db.counts(&account).unwrap().drafts_total, 1);

    // It waits while the composer is open.
    assert!(!db.has_changes(&account).unwrap());
    db.close_drafts(&account).unwrap();
    assert_eq!(db.draft_uploads(&account).unwrap().len(), 1);

    // Never uploaded, so discarding it leaves nothing for the server.
    db.discard_draft(&id).unwrap();
    assert!(!db.has_changes(&account).unwrap());
    assert_eq!(found(&db, &account, "pears"), 0);
}

#[test]
fn replacing_a_draft_removes_only_the_older_server_copy() {
    let (mut db, account) = setup();
    let id = db.save_draft(&request(&account, None, "one")).unwrap();
    db.close_drafts(&account).unwrap();
    db.draft_uploaded(&account, &id, 1, "Drafts", "<1@x>")
        .unwrap();
    assert!(!db.has_changes(&account).unwrap());

    // Edited again while version 2 was on its way: version 3 is still unsent.
    db.save_draft(&request(&account, Some(&id), "two")).unwrap();
    db.save_draft(&request(&account, Some(&id), "three"))
        .unwrap();
    db.draft_uploaded(&account, &id, 2, "Drafts", "<2@x>")
        .unwrap();
    let removals = db.removals(&account).unwrap();
    assert_eq!(removals.len(), 1);
    assert_eq!(removals[0].message_id, "<1@x>");
    db.close_drafts(&account).unwrap();
    assert_eq!(db.draft_uploads(&account).unwrap()[0].revision, 3);

    // Sent while version 3 was on its way: that copy must go as well.
    db.discard_draft(&id).unwrap();
    db.draft_uploaded(&account, &id, 3, "Drafts", "<3@x>")
        .unwrap();
    let ids: Vec<_> = db
        .removals(&account)
        .unwrap()
        .into_iter()
        .map(|removal| removal.message_id)
        .collect();
    assert_eq!(ids, ["<1@x>", "<2@x>", "<3@x>"]);
}

#[test]
fn unsent_edits_survive_the_server_losing_the_draft() {
    let (mut db, account) = setup();
    let drafts = Folder {
        name: "Drafts".into(),
        role: "drafts",
        all_mail: false,
    };
    db.save_folders(&account, std::slice::from_ref(&drafts))
        .unwrap();
    db.enter_folder(&account, &drafts, Some(1)).unwrap();
    let id = db.save_draft(&request(&account, None, "one")).unwrap();
    db.draft_uploaded(&account, &id, 1, "Drafts", "<1@x>")
        .unwrap();
    db.locate(&id, 5, Some(1)).unwrap();
    db.save_draft(&request(&account, Some(&id), "edited"))
        .unwrap();

    db.reconcile(&account, &drafts, &HashMap::new()).unwrap();
    assert_eq!(db.load_draft(&id).unwrap().body, "edited");
    assert!(db.location(&id).unwrap().is_none());

    // Without unsent edits the server decides, as for any other message.
    db.draft_uploaded(&account, &id, 2, "Drafts", "<2@x>")
        .unwrap();
    db.locate(&id, 6, Some(1)).unwrap();
    db.reconcile(&account, &drafts, &HashMap::new()).unwrap();
    assert!(db.load_draft(&id).is_err());
}

#[test]
fn a_draft_waits_for_its_files_and_ordinary_mail_cannot_become_one() {
    let (mut db, account) = setup();
    let mut forward = request(&account, None, "see below");
    forward.content.attachments_from = Some("some-message".into());
    let id = db.save_draft(&forward).unwrap();
    db.close_drafts(&account).unwrap();
    assert!(db.draft_uploads(&account).unwrap().is_empty());
    assert!(db.draft_files(&id).unwrap().is_none());

    let input = SendInput {
        account_id: account.clone(),
        to: "a@b.test".into(),
        cc: String::new(),
        bcc: String::new(),
        subject: "Sent".into(),
        body: "Body".into(),
        attachments: vec![],
        reply_to_id: None,
        draft_id: None,
    };
    let owner = db.get_account(&account).unwrap();
    let sent = db.insert_outgoing(&owner, &input, "<s@x>", None).unwrap();
    let sent = sent.summary.id;
    assert!(db
        .save_draft(&request(&account, Some(&sent), "no"))
        .is_err());
    assert!(db.load_draft(&sent).is_err());
    db.discard_draft(&sent).unwrap();
    assert_eq!(db.get_message(&sent).unwrap().body_text, "Body");
}

#[test]
fn replies_carry_the_whole_conversation_and_nothing_else() {
    let thread = thread_from("<c@x>", "<b@x>", "<a@x><b@x>\r\n <c@x>").unwrap();
    assert_eq!(thread.parent, "<c@x>");
    assert_eq!(thread.references, "<a@x> <b@x> <c@x>");
    // Without References the parent's own parent is the best start.
    let thread = thread_from("<b@x>", "<a@x>", "").unwrap();
    assert_eq!(thread.references, "<a@x> <b@x>");
    assert!(thread_from("", "", "").is_none());
    assert!(message_id_list("<a\r\nBcc: x@y> plain <> <b c>").is_empty());

    let long: String = (0..60).map(|n| format!("<{n}@x> ")).collect();
    let thread = thread_from("<last@x>", "", &long).unwrap();
    let chain = message_id_list(&thread.references);
    assert_eq!(chain.len(), 21);
    assert_eq!((chain[0].as_str(), chain[1].as_str()), ("<0@x>", "<41@x>"));
}
