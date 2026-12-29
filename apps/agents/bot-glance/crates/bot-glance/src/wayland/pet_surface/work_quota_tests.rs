use super::*;

// 词库是进程全局的，装卸与读词的用例不能并行。
static LINES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn target(session: &str) -> WorkTarget {
    WorkTarget::bot(BackendId::Alma, "same-bot", Some(session.into()))
}

fn steps(count: usize) -> ProgressList {
    ProgressList {
        steps: (1..=count)
            .map(|n| ProgressStep {
                content: format!("step-{n}"),
                status: match n {
                    1 => ProgressStepStatus::Completed,
                    8 => ProgressStepStatus::InProgress,
                    _ => ProgressStepStatus::Pending,
                },
            })
            .collect(),
    }
}

#[test]
fn clicks_reach_and_render_every_step_and_return_to_summary() {
    let _guard = LINES.lock().unwrap();
    let mut work = WorkDisplay::default();
    let list = steps(40);
    work.update(
        target("a"),
        Some(WorkState::Working),
        Some("tool"),
        Some(list.clone()),
    );
    let mut bubble = work
        .present(Instant::now(), &BubbleContent::default(), &[], &[])
        .unwrap();
    assert!(bubble.text.contains("1/40 · step-8"), "{}", bubble.text);
    let metrics = BubbleMetrics::for_pet(220.0);
    let collapsed = measure_bubble(&bubble, None, metrics);
    let width = collapsed.card_w;
    bubble.click_progress(width / 2.0, width);
    let mut seen = Vec::new();
    for _ in 0..bubble.page_count() {
        let layout = measure_bubble(&bubble, None, metrics);
        assert!(layout.card_h > collapsed.card_h);
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 220, 600).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        draw_bubble_card(
            &cr,
            width + 2.0 * metrics.shadow_pad,
            layout,
            metrics,
            false,
            &bubble,
            None,
            ((1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
        );
        drop(cr);
        let start =
            (metrics.shadow_pad + layout.progress_offset_y.unwrap() + PROGRESS_BAR_H) as usize;
        let end = (metrics.shadow_pad + layout.card_h - metrics.pad_y) as usize;
        let stride = surface.stride() as usize;
        let pixels = surface.data().unwrap();
        assert!(pixels[start * stride..end * stride]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 200 && p[2] < 180));
        seen.extend_from_slice(bubble.page_steps());
        bubble.click_progress(width - 12.0, width);
    }
    assert_eq!(seen, list.steps);
    assert_eq!(bubble.progress_page, Some(0));
    bubble.click_progress(12.0, width);
    assert_eq!(bubble.page_steps().last().unwrap().content, "step-40");
    bubble.click_progress(width / 2.0, width);
    assert_eq!(
        measure_bubble(&bubble, None, metrics).card_h,
        collapsed.card_h
    );
    assert_eq!(bubble.work_target, Some(target("a")));
}

#[test]
fn progress_restores_after_temporary_bubble_and_shrinking_clamps_the_page() {
    let _guard = LINES.lock().unwrap();
    let now = Instant::now();
    let mut work = WorkDisplay::default();
    let busy = Some(WorkState::Working);
    work.update(target("a"), busy, None, Some(steps(40)));
    let empty = BubbleContent::default();
    let first = work.present(now, &empty, &[], &[]).unwrap();
    assert!(work.present(now, &first, &[], &[]).is_none());
    let mut restored = work.present(now, &empty, &[], &[]).unwrap();
    assert_eq!(restored, first);
    restored.click_progress(100.0, 200.0);
    restored.click_progress(10.0, 200.0);
    assert_eq!(restored.page_steps().last().unwrap().content, "step-40");
    work.update(target("a"), busy, None, Some(steps(1)));
    let done = work.present(now, &restored, &[], &[]).unwrap();
    assert_eq!(done.progress_page, Some(0));
    assert!(done.text.contains("1/1") && !done.text.contains("step-"));
    work.update(target("b"), busy, None, Some(steps(40)));
    let switched = work.present(now, &done, &[], &[]).unwrap();
    assert!(switched.progress_page.is_none());
}

#[test]
fn incremental_progress_is_session_scoped_and_terminal_or_empty_clears_it() {
    let _guard = LINES.lock().unwrap();
    let now = Instant::now();
    let mut work = WorkDisplay::default();
    let mut bubble = BubbleContent::default();
    let busy = Some(WorkState::Working);
    for (session, state, list, expected) in [
        ("a", busy, Some(steps(8)), true),
        ("a", busy, None, true),
        ("b", Some(WorkState::Thinking), None, false),
        ("a", busy, Some(steps(8)), true),
        ("b", busy, None, false),
        ("b", busy, Some(steps(8)), true),
        ("b", busy, Some(steps(0)), false),
        ("b", busy, Some(steps(8)), true),
        ("b", Some(WorkState::Waiting), None, false),
        ("b", busy, None, true),
        ("b", Some(WorkState::Success), Some(steps(8)), false),
        ("b", busy, None, false),
        ("b", busy, Some(steps(8)), true),
        ("b", Some(WorkState::Error), None, false),
    ] {
        assert!(work.update(target(session), state, None, list));
        bubble = work.present(now, &bubble, &[], &[]).unwrap();
        assert_eq!(bubble.work_target, Some(target(session)));
        assert_eq!(bubble.progress.is_some(), expected);
        assert_eq!(bubble.text.contains("step-8"), expected);
    }
    assert!(!work.update(target("a"), None, None, None));
    assert!(work.update(target("b"), None, None, None));
    assert!(work.state.is_none());
}

#[test]
fn tick_rotates_at_six_seconds_and_keeps_task_and_click_target_together() {
    let _guard = LINES.lock().unwrap();
    let now = Instant::now();
    let mut work = WorkDisplay::default();
    let busy = Some(WorkState::Working);
    work.update(target("a"), busy, None, None);
    let first = work
        .present(now, &BubbleContent::default(), &[], &[])
        .unwrap();
    let at = |ms| now + Duration::from_millis(ms);
    assert!(work.present(at(5999), &first, &[], &[]).is_none());
    let next = work.present(at(6000), &first, &[], &[]).unwrap();
    assert_ne!(first.text, next.text);
    work.update(target("b"), busy, Some("pinned"), None);
    assert!(work.present(at(6100), &next, &[], &[]).is_none());
    assert_eq!(next.work_target, Some(target("a")));
    let task = work.present(at(12000), &next, &[], &[]).unwrap();
    assert_eq!(task.work_target, Some(target("b")));
    assert_eq!(task.text, "pinned");
    assert!(work.present(at(19000), &task, &[], &[]).is_none());
}

#[test]
fn watch_checks_activity_and_clears_only_its_own_snapshot() {
    use bot_glance_dsh_adapter::dsh_client::{SessionMeta, WorkEvent};
    use serde_json::json;
    let _guard = LINES.lock().unwrap();
    let now = Instant::now();
    let mut machine = WorkStatusMachine::new(false);
    let meta = SessionMeta {
        session_id: "a".into(),
        origin: None,
        delegation_depth: None,
    };
    for (seq, event_type, data) in [
        (1, "tool/result", json!({})),
        (2, "turn/end", json!({"reason":{"kind":"completed"}})),
    ] {
        let event = WorkEvent {
            session_id: "a".into(),
            meta: meta.clone(),
            event_type: event_type.into(),
            seq,
            data,
        };
        watch_snapshot(
            &mut machine,
            WatchInput::Work {
                meta: meta.clone(),
                event,
                now,
            },
            now,
        );
    }
    let due = now + Duration::from_millis(1500);
    let done = watch_snapshot(&mut machine, WatchInput::Tick(due), due).unwrap();
    assert_eq!(done.state, Some(WorkState::Success));
    let reset = watch_snapshot(&mut machine, WatchInput::EnterFallback, due).unwrap();
    assert_eq!(reset.state, None);
    let mut work = WorkDisplay::default();
    let mut watch = WorkTarget {
        backend: BackendId::Dsh,
        bot_id: None,
        conversation: done.session_id,
        watch: true,
    };
    let busy = Some(WorkState::Working);
    work.update(watch.clone(), busy, None, Some(steps(8)));
    let shown = work
        .present(due, &BubbleContent::default(), &[], &[])
        .unwrap();
    assert!(shown.progress.is_some());
    work.update(watch.clone(), busy, None, None);
    assert!(work
        .present(due, &shown, &[], &[])
        .unwrap()
        .progress
        .is_none());
    watch.conversation = reset.session_id;
    assert!(work.update(watch.clone(), reset.state, None, None));
    assert!(work.state.is_none());
    work.update(target("a"), busy, None, Some(steps(8)));
    assert!(!work.update(watch, reset.state, None, None));
    assert_eq!(work.target, Some(target("a")));
}

fn world(config: &Config) -> NativePetWorld {
    NativePetWorld {
        instances: Vec::new(),
        roots: PetRoots {
            package_root: PathBuf::new(),
            user_root: PathBuf::new(),
        },
        done_toast_secs: 0,
        long_press_ms: 0,
        quota_cfg: config.pet.quota.clone(),
        magpie_url: config.pet.magpie_url.clone(),
        balance_enabled: config.pet.balance_enabled,
        quota_tracker: quota::Tracker::default(),
        quota_readings: Vec::new(),
        last_quota_poll: None,
        quota_rx: None,
        quota_manual_pending: false,
    }
}

fn reading(plan: &str, remaining: f64) -> QuotaReading {
    QuotaReading {
        plan_id: plan.into(),
        window_id: "day".into(),
        plan: plan.into(),
        window: "day".into(),
        remaining,
        source: "magpie".into(),
        resets_at: String::new(),
        stale: false,
    }
}

#[test]
fn manual_query_answers_selected_plan_and_consumes_unrelated_crossing() {
    let _guard = LINES.lock().unwrap();
    let mut config = Config::default();
    config.pet.balance_enabled = true;
    config.pet.quota.display = "selected/day".into();
    let mut world = world(&config);
    let rows = |other| vec![reading("selected", 73.0), reading("other", other)];
    assert!(world.quota_reply(rows(90.0), false).is_none());
    let answer = world.quota_reply(rows(10.0), true).unwrap();
    assert!(
        answer.contains("selected") && answer.contains("73%"),
        "{answer}"
    );
    assert!(world.quota_reply(rows(10.0), false).is_none());
    assert!(world.quota_reply(rows(90.0), false).is_none());
    assert!(world.quota_reply(rows(10.0), false).is_some());
    config.pet.balance_enabled = false;
    world.apply_config(&config);
    assert!(world.quota_reply(rows(0.0), true).is_none());
    assert!(world.quota_readings().is_empty());
}

#[test]
fn empty_line_pools_hide_task_steps_meme_and_quota_without_losing_steps() {
    use std::io::Write;
    let _guard = LINES.lock().unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!(".silent-lines-{}.json", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    file.write_all(
        br#"{"version":1,"lines":{"work.working":[],"work.error":[],"balance.query":[]}}"#,
    )
    .unwrap();
    let loaded = lines::load(path.to_str().unwrap());
    std::fs::remove_file(path).unwrap();
    loaded.unwrap();
    let mut config = Config::default();
    config.pet.balance_enabled = true;
    let answer = world(&config).quota_reply(vec![reading("A", 42.0)], true);
    let now = Instant::now();
    let mut work = WorkDisplay::default();
    let memes = [MemeEntry {
        name: "oops".into(),
        path: "oops.png".into(),
        desc: String::new(),
    }];
    let shown = BubbleContent::default();
    work.update(
        target("a"),
        Some(WorkState::Working),
        Some("task"),
        Some(steps(8)),
    );
    let silent = work.present(now, &shown, &[], &memes).unwrap();
    work.update(target("a"), Some(WorkState::Thinking), None, None);
    let visible = work.present(now, &silent, &[], &memes).unwrap();
    work.update(target("a"), Some(WorkState::Error), Some("failure"), None);
    let error = work.present(now, &visible, &[], &memes).unwrap();
    lines::clear();
    assert!(answer.is_none());
    assert!(!silent.is_visible() && silent.progress.is_none());
    assert!(visible.text.contains("step-8"));
    assert!(!error.is_visible() && error.image_name.is_none());
}

#[test]
fn reload_discards_old_request_and_crossing_baseline() {
    let _guard = LINES.lock().unwrap();
    let mut config = Config::default();
    config.pet.balance_enabled = true;
    let mut world = world(&config);
    for change in 0..4 {
        let (tx, rx) = std_mpsc::sync_channel(1);
        world.quota_rx = Some(rx);
        world.last_quota_poll = Some(Instant::now());
        world.quota_manual_pending = true;
        world.quota_readings = vec![reading("A", 90.0)];
        world
            .quota_tracker
            .observe(&world.quota_readings, &world.quota_cfg);
        world.apply_config(&config);
        assert!(world.quota_rx.is_some());
        match change {
            0 => config.pet.quota.thresholds = vec![30],
            1 => config.pet.magpie_url = "http://127.0.0.1:12345".into(),
            2 => config.pet.quota.source = "usagebar".into(),
            _ => config.pet.balance_enabled = false,
        }
        world.apply_config(&config);
        assert!(tx.send(Some(vec![reading("A", 10.0)])).is_err());
        assert!(world.quota_readings().is_empty());
        assert!(!world.quota_manual_pending && world.last_quota_poll.is_none());
        assert!(world
            .quota_tracker
            .observe(&[reading("A", 10.0)], &world.quota_cfg)
            .is_none());
    }
}
