//! T-In-C 契约回归：输入折叠器（S7.2，纯数据层无平台依赖）。
//!
//! | 编号 | 契约 |
//! |---|---|
//! | T-In-C01 | 键边缘：按下/抬起按集合差算；**自动重发幂等**（重复 down 不二次 pressed）；held 含本帧新按 |
//! | T-In-C02 | 鼠标：位置覆盖、delta 相对上一快照（首帧 0）；按钮三态（held/pressed/released） |
//! | T-In-C03 | 文本与窗口尺寸是**一次性**数据（快照取走即清）；键名/按钮名 round-trip；is_down 未列举名 = 未按 |
//! | T-In-C05 | 滚轮（S12-3）：同帧多事件**相加**折叠；一次性（快照取走即清）；trace `wheel` 记法解析 |

use nes_render_api::input::{InputCollector, InputEvent, Key, MouseButton};
use nes_render_api::math::Vec2;

#[test]
fn malformed_vectors_do_not_erase_valid_samples_or_shift_the_mouse_baseline() {
    let mut c = InputCollector::new();
    c.push(InputEvent::MouseMove { x: f32::NAN, y: 1.0 });
    c.frame();
    c.push(InputEvent::MouseMove { x: 5.0, y: 7.0 });
    c.push(InputEvent::MouseMove { x: 6.0, y: f32::INFINITY });
    c.push(InputEvent::Wheel { x: 1.0, y: 2.0 });
    c.push(InputEvent::Wheel { x: f32::NEG_INFINITY, y: 1.0 });
    c.push(InputEvent::Wheel { x: 9.0, y: f32::NAN });
    c.push(InputEvent::Wheel { x: 0.5, y: -1.0 });
    let first = c.frame();
    assert_eq!(first.wheel, Vec2::new(1.5, 1.0));
    assert_eq!(first.mouse, Vec2::new(5.0, 7.0));
    assert_eq!(first.mouse_delta, Vec2::new(0.0, 0.0));
    c.push(InputEvent::MouseMove { x: 8.0, y: 6.0 });
    assert_eq!(c.frame().mouse_delta, Vec2::new(3.0, -1.0));
}

#[test]
fn extreme_finite_samples_keep_snapshot_arithmetic_finite() {
    let mut c = InputCollector::new();
    let (x, y) = (f32::MAX, f32::MIN);
    c.push(InputEvent::MouseMove { x: y, y: x });
    c.frame();
    c.push(InputEvent::MouseMove { x, y });
    c.push(InputEvent::Wheel { x, y });
    c.push(InputEvent::Wheel { x, y });
    let frame = c.frame();
    assert_eq!(frame.mouse_delta, Vec2::new(x, y));
    assert_eq!(frame.wheel, Vec2::new(x, y));
    assert_eq!(c.frame().wheel, Vec2::new(0.0, 0.0));
}

#[test]
fn trace_inline_comments_keep_physical_line_numbers() {
    use nes_render_api::input::parse_trace;
    let trace = parse_trace("# header\n3 char 104 char 105 # text\n5 wheel 0 1.5 # scroll").unwrap();
    assert_eq!(trace[0].events, [InputEvent::Char(104), InputEvent::Char(105)]);
    assert_eq!(trace[1].events, [InputEvent::Wheel { x: 0.0, y: 1.5 }]);
    let err = parse_trace("\n# header\n1 wheel 0 # missing Y").unwrap_err();
    assert!(err.contains("第 3 行") && err.contains("缺 Y"));
}

#[test]
fn trace_rejects_nonfinite_coordinates_before_replay() {
    use nes_render_api::input::parse_trace;
    for event in ["mouse_move", "wheel"] {
        for bad in ["NaN", "inf", "-inf", "1e99"] {
            for (axis, args) in [("X", format!("{bad} 1")), ("Y", format!("1 {bad}"))] {
                let text = format!("0 char 65\n# next sample\n0 {event} {args}");
                let err = parse_trace(&text).unwrap_err();
                assert!(err.contains(&format!("第 3 行：{event} {axis}")), "{err}");
            }
        }
    }
    let trace = parse_trace("0 mouse_move -1.25 2e2 wheel 0 -0.25").unwrap();
    assert_eq!(trace[0].events, [
        InputEvent::MouseMove { x: -1.25, y: 200.0 },
        InputEvent::Wheel { x: 0.0, y: -0.25 },
    ]);
}

#[test]
fn trace_checks_each_line_when_reusing_the_previous_batch() {
    use nes_render_api::input::parse_trace;
    let mut text = "7 char 65 char 66\n".repeat(4096);
    let trace = parse_trace(&text).unwrap();
    assert_eq!(trace.len(), 1);
    assert_eq!(trace[0].events.len(), 8192);
    assert!(trace[0].events.chunks_exact(2).all(|pair| {
        pair == [InputEvent::Char(65), InputEvent::Char(66)]
    }));
    text.push_str("7 # no events");
    assert_eq!(parse_trace(&text).unwrap_err(), "第 4097 行：帧 7 无事件");
}

#[test]
fn trace_merges_many_interleaved_frames_in_source_order() {
    use nes_render_api::input::parse_trace;
    use std::fmt::Write;
    let mut text = String::new();
    for unit in 65..69 {
        for frame in (0..2048).rev() {
            writeln!(text, "{frame} char {unit}").unwrap();
        }
    }
    let trace = parse_trace(&text).unwrap();
    assert_eq!(trace.len(), 2048);
    for (frame, batch) in trace.iter().enumerate() {
        assert_eq!(batch.frame, frame as u64);
        assert_eq!(batch.events, [65, 66, 67, 68].map(InputEvent::Char));
    }
}

/// T-In-C01：键盘边缘与重发幂等。
#[test]
fn t_in_c01_key_edges_and_repeat_idempotent() {
    let mut c = InputCollector::new();
    // 帧 1：W 按下（含自动重发 ×3 —— 集合语义天然幂等）。
    for _ in 0..4 {
        c.push(InputEvent::Key { key: Key::W, down: true });
    }
    c.push(InputEvent::Key { key: Key::LShift, down: true });
    let s1 = c.frame();
    assert!(s1.held.contains(&Key::W) && s1.held.contains(&Key::LShift));
    assert!(s1.pressed.contains(&Key::W) && s1.pressed.contains(&Key::LShift));
    assert!(s1.released.is_empty());

    // 帧 2：只有重发（无新边缘）。
    c.push(InputEvent::Key { key: Key::W, down: true });
    let s2 = c.frame();
    assert!(s2.held.contains(&Key::W), "仍按住");
    assert!(s2.pressed.is_empty(), "重发不产生第二次 pressed");
    assert!(s2.released.is_empty());

    // 帧 3：W 抬起。
    c.push(InputEvent::Key { key: Key::W, down: false });
    let s3 = c.frame();
    assert!(!s3.held.contains(&Key::W));
    assert!(s3.released.contains(&Key::W));
    assert!(s3.held.contains(&Key::LShift), "其他键不受影响");

    // 帧 4：**同帧脉冲** —— D 按下又抬起（快点击/注入节奏 < 一帧）：
    // pressed 如实记录，held=false，不产生 released（干净单帧脉冲）。
    c.push(InputEvent::Key { key: Key::D, down: true });
    c.push(InputEvent::Key { key: Key::D, down: false });
    let s4 = c.frame();
    assert!(s4.pressed.contains(&Key::D), "脉冲可见");
    assert!(!s4.held.contains(&Key::D));
    assert!(!s4.released.contains(&Key::D), "从未按住过 → 无 released 边缘");
}

/// T-In-C02：鼠标位置、增量、按钮三态。
#[test]
fn t_in_c02_mouse_position_delta_buttons() {
    let mut c = InputCollector::new();
    // 帧 1：移动到 (10,20)（首帧 delta = 0）+ 左键按下。
    c.push(InputEvent::MouseMove { x: 10.0, y: 20.0 });
    c.push(InputEvent::MouseButton { button: MouseButton::Left, down: true });
    let s1 = c.frame();
    assert_eq!(s1.mouse, Vec2::new(10.0, 20.0));
    assert_eq!(s1.mouse_delta, Vec2::new(0.0, 0.0), "首帧无增量基准");
    assert!(s1.buttons_held[MouseButton::Left.index()]);
    assert!(s1.buttons_pressed[MouseButton::Left.index()]);

    // 帧 2：移动 (30,50) —— delta = (20,30)；左键保持（无边缘）。
    c.push(InputEvent::MouseMove { x: 30.0, y: 50.0 });
    let s2 = c.frame();
    assert_eq!(s2.mouse_delta, Vec2::new(20.0, 30.0));
    assert!(s2.buttons_held[MouseButton::Left.index()]);
    assert!(!s2.buttons_pressed[MouseButton::Left.index()]);

    // 帧 3：左键抬起 + 右键按下（同帧双向）。
    c.push(InputEvent::MouseButton { button: MouseButton::Left, down: false });
    c.push(InputEvent::MouseButton { button: MouseButton::Right, down: true });
    let s3 = c.frame();
    assert!(!s3.buttons_held[MouseButton::Left.index()]);
    assert!(s3.buttons_released[MouseButton::Left.index()]);
    assert!(s3.buttons_pressed[MouseButton::Right.index()]);
    assert_eq!(s3.mouse_delta, Vec2::new(0.0, 0.0), "无移动事件无增量");
}

/// T-In-C03：一次性数据、名字 round-trip、is_down 口径。
#[test]
fn t_in_c03_transient_data_and_names() {
    let mut c = InputCollector::new();
    c.push(InputEvent::Char(b'h' as u32));
    c.push(InputEvent::Char(0x0D));
    c.push(InputEvent::Resize { w: 768, h: 432 });
    let s1 = c.frame();
    assert_eq!(s1.text, vec![b'h' as u32, 0x0D]);
    assert_eq!(s1.resized, Some((768, 432)));

    // 帧 2 无新事件：text 空、resize None（取走即清）。
    let s2 = c.frame();
    assert!(s2.text.is_empty());
    assert_eq!(s2.resized, None);

    // 名字 round-trip（信号载荷与脚本探针共用）。
    for k in [Key::W, Key::ArrowRight, Key::Num7, Key::Escape, Key::RCtrl] {
        assert_eq!(Key::from_name(&k.name()), Some(k), "{k:?}");
    }
    assert_eq!(Key::from_name("Other(99)"), None, "未列举名不解析");
    assert_eq!(MouseButton::from_name(MouseButton::Middle.name()), Some(MouseButton::Middle));

    // is_down：held 里的键真、未列举名假。
    c.push(InputEvent::Key { key: Key::W, down: true });
    let s3 = c.frame();
    assert!(s3.is_down("W"));
    assert!(!s3.is_down("ArrowLeft"));
    assert!(!s3.is_down("NoSuchKey"), "未列举 = 未按（不猜）");
}

/// T-In-C05：滚轮折叠与一次性（S12-3 additive —— 既有字段口径不动）。
#[test]
fn t_in_c05_wheel_folds_clears_and_parses() {
    use nes_render_api::input::parse_trace;
    let mut c = InputCollector::new();
    // 同帧多事件相加（量语义：+2 格再 -1 格 = +1 格；x 保留水平源字段）。
    c.push(InputEvent::Wheel { x: 0.0, y: 2.0 });
    c.push(InputEvent::Wheel { x: 0.0, y: -1.0 });
    c.push(InputEvent::Wheel { x: 0.0, y: 0.5 });
    let s1 = c.frame();
    assert_eq!(s1.wheel, Vec2::new(0.0, 1.5), "同帧相加，+y=向上");

    // 一次性：下一帧无滚轮事件 → 回零（同 text 口径）。
    let s2 = c.frame();
    assert_eq!(s2.wheel, Vec2::new(0.0, 0.0));

    // trace 记法：headless 回放覆盖（小数如实解析，负号 = 向下）。
    let trace = parse_trace("0 wheel 0 1.5\n1 wheel 0 -3").expect("解析");
    assert_eq!(trace.len(), 2);
    assert_eq!(trace[0].events, vec![InputEvent::Wheel { x: 0.0, y: 1.5 }]);
    assert_eq!(trace[1].events, vec![InputEvent::Wheel { x: 0.0, y: -3.0 }]);

    // 错误口径：缺 X / 缺 Y 指名行。
    assert!(parse_trace("0 wheel").unwrap_err().contains("缺 X"));
    assert!(parse_trace("0 wheel 0").unwrap_err().contains("缺 Y"));
}

/// T-In-C04：轨迹解析（S7.3）—— 全事件族 round-trip、注释/空行、
/// 同帧合并、未知记法/未知键名如实报错带行号。
#[test]
fn t_in_c04_parse_trace() {
    use nes_render_api::input::parse_trace;
    let text = "# 注释\n\n0 key_down W mouse_move 10 20\n1 char 104 char 13\n2 key_up W mouse_down left resize 800 600\n0 key_down LShift";
    let trace = parse_trace(text).expect("解析");
    assert_eq!(trace.len(), 3, "帧 0 两行合并");
    assert_eq!(trace[0].frame, 0);
    assert_eq!(
        trace[0].events,
        vec![
            InputEvent::Key { key: Key::W, down: true },
            InputEvent::MouseMove { x: 10.0, y: 20.0 },
            InputEvent::Key { key: Key::LShift, down: true },
        ],
        "同帧合并按出现序"
    );
    assert_eq!(trace[1].events, vec![InputEvent::Char(104), InputEvent::Char(13)]);
    assert_eq!(trace[2].events.len(), 3);

    // 错误口径：未知键名 / 未知事件 / 缺参数 —— 指名行。
    assert!(parse_trace("0 key_down NOPE").unwrap_err().contains("未知键名"));
    assert!(parse_trace("0 teleport").unwrap_err().contains("未知事件"));
    assert!(parse_trace("0 key_down").unwrap_err().contains("缺名"));
    assert!(parse_trace("later key_down W").unwrap_err().contains("帧号"));
    assert!(parse_trace("").unwrap().is_empty(), "空文本 = 空轨迹");
}
