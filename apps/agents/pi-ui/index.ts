// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * pi-ui — 自写 UI 扩展（替换 pi-powerline-footer 的部分功能）
 *
 * v2 架构（全屏布局 + editor 定制）：
 *   1. 启动欢迎 header（WelcomeHeader，垂直居中全屏，agent_start 后收起）
 *   2. 自定义 editor（圆角边框 + 状态色 + 占位符 + status bar 融入上边框 + 工作态 spinner）
 *   3. pet widget（belowEditor，猫猫 + 会话信息侧栏，带眨眼/庆祝）
 *
 * 与其他扩展的互动：
 *   - global-context: 读其 settings 配置展示"实际注入的 context 文件数"
 *   - pi-powerline-footer: 监听 model_select 防止其 setHeader(undefined) 清空白己的 header
 *
 * 关键修复（v2）：
 *   - mood 回落：context 降回 <70% 时恢复 idle（原 bug 永远卡 worried/error）
 *   - inputFlash 接线：提交瞬间 editor 边框高亮（原死代码）
 *   - triggerModelFlash 单例化：快速切换模型不再叠加泄漏
 *   - 异步 agenote health：不阻塞 session_start 主路径
 *   - 终端标题：OSC 序列设置标签页标题为 "pi · 项目名"
 */

import type {
  ExtensionAPI,
  ExtensionContext,
  ReadonlyFooterDataProvider,
} from "@earendil-works/pi-coding-agent";
import type { TUI } from "@earendil-works/pi-tui";
import { basename } from "node:path";
import { readSettings } from "./data/settings.ts";
import {
  collectLoaded,
  collectRecentSessions,
  discoverContextFiles,
  discoverLocalExtensions,
  discoverLocalTemplates,
  runAgenoteHealth,
  runAgenoteHealthAsync,
  type LoadedCounts,
} from "./data/plugin-bridge.ts";
import {
  createWelcomeHeader,
  pickWelcomeTips,
  type WelcomeData,
} from "./widgets/welcome-box.ts";
import { GitStatusPoller, createEmptyFooter } from "./widgets/status-bar.ts";
import {
  makeAnimState,
  startAnimation,
  triggerModelFlash,
  triggerSubmitFlash,
  type AnimationState,
} from "./shared/animations.ts";
import type { FooterState, WorkState } from "./shared/types.ts";
import { createPetWidget, setPetMood } from "./widgets/pet.ts";
import {
  createPiEditorFactory,
  type EditorStatusInfo,
} from "./widgets/editor.ts";

interface UiCache {
  welcome: WelcomeData | null;
  footer: FooterState;
  anim: AnimationState;
  tuiRef: TUI | null;
  sessionStartMs: number;
  /** 启动动画 + 长驻 tick 的句柄（用于 agent_start 收起 welcome 时停启动动画部分） */
  tickHandle: {
    stop: () => void;
    scheduleBlink: () => void;
  } | null;
  warnedAt90: boolean;
  welcomeActive: boolean;
  /** 工作状态机（驱动 editor spinner / 边框脉冲 / 庆祝） */
  workState: WorkState;
  /** agent_start 的 epoch ms（用于 editor 显示用时） */
  workStartMs: number;
  /** spinner 帧索引（由 200ms tick 递增） */
  spinnerIndex: number;
  /** spinner tick 定时器（agent 思考期间跑，agent_settled 停） */
  spinnerTimer: ReturnType<typeof setInterval> | null;
  /** 长任务阈值（≥此值触发完成庆祝）ms */
  celebrationThresholdMs: number;
  /** git 状态后台轮询器 */
  gitPoller: GitStatusPoller | null;
}

export default function piUiExtension(pi: ExtensionAPI): void {
  const sessionStartMs = Date.now();

  const cache: UiCache = {
    welcome: null,
    footer: {
      modelName: "...",
      providerName: "...",
      cwd: process.cwd(),
      gitBranch: null,
      contextPercent: null,
      contextTokens: null,
      contextWindow: 0,
      sessionStartMs,
    },
    anim: makeAnimState(),
    tuiRef: null,
    sessionStartMs,
    tickHandle: null,
    warnedAt90: false,
    welcomeActive: false,
    workState: "idle",
    workStartMs: 0,
    spinnerIndex: 0,
    spinnerTimer: null,
    celebrationThresholdMs: 15_000,
    gitPoller: null,
  };

  function refreshCacheFromCtx(ctx: ExtensionContext): void {
    const settings = readSettings();
    const loaded: LoadedCounts = {
      contextFiles: discoverContextFiles(settings),
      ...collectLoaded(pi),
      extensions: discoverLocalExtensions(),
      templates: discoverLocalTemplates(),
    };
    const modelName = ctx.model?.name ?? ctx.model?.id ?? "no model";
    const providerName = ctx.model?.provider ?? "unknown";
    cache.footer.modelName = modelName;
    cache.footer.providerName = providerName;
    cache.footer.cwd = ctx.cwd ?? process.cwd();

    try {
      cache.footer.thinkingLevel = pi.getThinkingLevel();
    } catch {
      cache.footer.thinkingLevel = "off";
    }

    const usage = ctx.getContextUsage?.();
    cache.footer.contextPercent = usage?.percent ?? null;
    cache.footer.contextTokens = usage?.tokens ?? null;
    cache.footer.contextWindow = usage?.contextWindow ?? 0;

    const tips = pickWelcomeTips(3);
    // 异步加载 agenote：首屏 available=false（不显示该区），数据到达后刷新
    const agenote = runAgenoteHealth();

    cache.welcome = {
      modelName,
      providerName,
      tips,
      loaded,
      recent: [],
      agenote,
    };
  }

  function requestRender(): void {
    cache.tuiRef?.requestRender();
  }

  /**
   * 弹性补白 header：返回空白行把 editor+pet 顶到终端底部。
   *
   * pi 的 ui 树是自上而下顺序渲染（无 flex/expand），editor+pet 之后
   * 不补空行，导致内容少时底部残留旧内容。这个 header 在 welcome 收起
   * 后持续返回补白行：chat 内容少时中间留白把 editor 顶到底；chat 内容
   * 多时补白被自然滚动出顶部（pi 差分渲染处理溢出）。
   */
  function setFlexHeader(ctx: ExtensionContext): void {
    ctx.ui.setHeader(() => ({
      invalidate() {},
      render(_width: number): string[] {
        const rows =
          (cache.tuiRef as unknown as { terminal?: { rows: number } })
            ?.terminal?.rows ??
          process.stdout.rows ??
          24;
        // editor 3 行 + pet 5 行 + chat 预留 8 行 = 16，其余补白
        const pad = Math.max(0, rows - 16);
        return Array.from({ length: pad }, () => "");
      },
    }));
  }

  /** 读 editor 实时状态（供 PiEditor.render 调用） */
  function getEditorStatus(): EditorStatusInfo {
    const git = cache.gitPoller?.read() ?? { dirty: 0, aheadBehind: "" };
    return {
      workState: cache.workState,
      workStartMs: cache.workStartMs,
      spinnerIndex: cache.spinnerIndex,
      gitBranch: cache.footer.gitBranch,
      gitDirty: git.dirty,
      gitAheadBehind: git.aheadBehind,
    };
  }

  /** 设置终端标签页标题（OSC 0 序列） */
  function setTerminalTitle(title: string): void {
    try {
      process.stdout.write(`\x1b]0;${title}\x07`);
    } catch {
      // 静默：终端可能不支持 OSC
    }
  }

  // ── spinner tick：仅在 agent 思考期间跑 ─────────────────────────────
  function startSpinner(): void {
    if (cache.spinnerTimer) return;
    cache.spinnerTimer = setInterval(() => {
      cache.spinnerIndex = (cache.spinnerIndex + 1) % 10;
      requestRender();
    }, 100);
  }
  function stopSpinner(): void {
    if (cache.spinnerTimer) {
      clearInterval(cache.spinnerTimer);
      cache.spinnerTimer = null;
    }
  }

  // ── session_start：注册 header + editor + footer + pet ─────────────

  pi.on("session_start", async (event, ctx) => {
    const isTui = (ctx as { mode?: string }).mode === "tui";
    if (!isTui) return;
    if (!ctx.hasUI) return;

    refreshCacheFromCtx(ctx);

    // 终端标题：pi · 项目名
    const projName = basename(ctx.cwd ?? process.cwd());
    setTerminalTitle(`pi · ${projName}`);

    // 隐藏内置 footer。footerData 的 getGitBranch() 用于首次同步分支名，
    // 之后由 GitStatusPoller 后台轮询维护。
    ctx.ui.setFooter(
      createEmptyFooter((fd: unknown) => {
        if (cache.footer.gitBranch === null) {
          cache.footer.gitBranch = (
            fd as ReadonlyFooterDataProvider
          ).getGitBranch();
        }
      }) as never,
    );

    // git 状态后台轮询（editor 上边框消费）
    cache.gitPoller = new GitStatusPoller(() => requestRender());
    cache.gitPoller.setHasBranch(cache.footer.gitBranch !== null);
    cache.gitPoller.start(5000);

    // 注册自定义 editor（圆角边框 + 状态色 + 占位符 + status bar 融入上边框）
    // theme 回调：从 ctx.ui.theme 读 pi 的 Theme（fg/bold），editor 内部着色需要
    ctx.ui.setEditorComponent?.(
      createPiEditorFactory(
        () => cache.footer,
        () => cache.anim,
        getEditorStatus,
        () => ctx.ui.theme as unknown as { fg: (k: string, s: string) => string; bold?: (s: string) => string },
      ),
    );

    // working indicator（保持原有 braille frames）
    try {
      ctx.ui.setWorkingIndicator?.({
        frames: ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
        intervalMs: 80,
      });
    } catch {}

    // Pet widget（每次 session_start 注册，含 /new）
    createPetWidget(
      ctx.ui,
      () => cache.footer,
      () => cache.anim,
    );
    setPetMood(cache.anim, "idle");
    // nextBlinkMs 已在 makeAnimState() 内初始化（startup 分支会重新 makeAnimState）

    // 异步刷新 agenote health（不阻塞首屏）
    void runAgenoteHealthAsync().then((agenote) => {
      if (cache.welcome) {
        cache.welcome.agenote = agenote;
        requestRender();
      }
    });

    // ── Header：仅 startup reason 注册 welcome（垂直居中全屏） ──
    if (event.reason === "startup") {
      cache.welcomeActive = true;
      cache.anim = makeAnimState();
      if (cache.tickHandle) cache.tickHandle.stop();
      cache.tickHandle = startAnimation(
        cache.anim,
        () => requestRender(),
        5000,
      );

      const welcomeFactory = createWelcomeHeader(
        () =>
          cache.welcome ?? {
            modelName: "loading...",
            providerName: "",
            tips: [],
            loaded: {
              contextFiles: [],
              tools: 0,
              commands: 0,
              skills: 0,
              extensions: 0,
              templates: 0,
            },
            recent: [],
            agenote: null,
          },
        () => cache.anim,
        () => ({
          width:
            (cache.tuiRef as unknown as { terminal?: { columns: number } })
              ?.terminal?.columns ??
            process.stdout.columns ??
            80,
          height:
            (cache.tuiRef as unknown as { terminal?: { rows: number } })
              ?.terminal?.rows ??
            process.stdout.rows ??
            24,
        }),
        // welcomeActive：决定是否补白撑满屏幕
        () => cache.welcomeActive,
        // reservedHeight：editor(3行: 顶边框+内容+底边框) + pet(5行) + 间隔(2行) = 10
        10,
      );

      ctx.ui.setHeader((tui, _theme) => {
        cache.tuiRef = tui as TUI;
        return welcomeFactory(tui, _theme);
      });

      // Recent sessions 异步加载
      void collectRecentSessions(ctx.cwd).then((recent) => {
        if (cache.welcome) {
          cache.welcome.recent = recent;
          requestRender();
        }
      });
    } else {
      // /new、resume、fork：无 welcome，但需要弹性补白 header 把 editor 顶到底
      // （pi 的 resetExtensionUI 会清空 header，必须重新设）
      cache.welcomeActive = false;
      setFlexHeader(ctx);
      // 重置眨眼计时（上次会话可能持续很久，nextBlinkMs 已过期）
      cache.anim.nextBlinkMs =
        Date.now() + 5500 + Math.floor(Math.random() * 3300);
      cache.anim.blinkClosing = 0;
      // /new 后重新启动 tick（agent_start 收起 welcome 时只 stop 了启动动画部分）
      if (!cache.tickHandle) {
        cache.anim.active = 0;
        cache.tickHandle = startAnimation(
          cache.anim,
          () => requestRender(),
          0, // activeMs=0：直接进慢速长驻 tick
        );
      }
    }
  });

  // ── agent_start：收起 welcome + 切工作态 + spinner ─────────────────

  pi.on("agent_start", async (_event, ctx) => {
    cache.anim.petMood = "thinking";
    cache.anim.petMoodStartMs = Date.now();
    cache.workState = "thinking";
    cache.workStartMs = Date.now();
    startSpinner();

    // 收起 welcome header：改为"弹性填充 header"
    // 返回空白行把 chat 推到屏幕中下部、editor+pet 推到底部。
    if (cache.welcomeActive) {
      cache.welcomeActive = false;
      setFlexHeader(ctx);
    }
    requestRender();
  });

  // ── agent_end / agent_settled：完成态 + 庆祝 ───────────────────────

  pi.on("agent_end", async (_event, _ctx) => {
    cache.anim.petMood = "happy";
    cache.anim.petMoodStartMs = Date.now();
    setTimeout(() => {
      if (cache.anim.petMood === "happy") {
        cache.anim.petMood = "idle";
        cache.anim.petMoodStartMs = Date.now();
      }
    }, 3000);
  });

  pi.on("agent_settled", async (_event, ctx) => {
    const elapsedMs = Date.now() - cache.workStartMs;
    cache.workState = "idle";
    stopSpinner();

    // 完成庆祝：长任务（≥15s）结束时给个用时通知
    if (elapsedMs >= cache.celebrationThresholdMs) {
      const sec = Math.round(elapsedMs / 1000);
      try {
        ctx.ui.notify?.(`✓ Done in ${sec}s`, "info");
      } catch {}
    } else {
      try {
        ctx.ui.notify?.("✓ Agent finished", "info");
      } catch {}
    }
    requestRender();
  });

  // ── input：listening mood + 提交闪烁接线 ───────────────────────────

  pi.on("input", async (_event, _ctx) => {
    cache.anim.petMood = "listening";
    cache.anim.petMoodStartMs = Date.now();
    // inputFlash 原死代码，现在接线：由 editor borderPainter 消费
    // 但 input 事件是每次按键都触发，这里只用于 mood 切换。
    // 真正的"提交闪烁"在下面 input 事件的 submit 行为……
    // 注意：pi 的 input 事件在提交后才触发（不是每次按键），所以可安全用作提交闪烁。
    triggerSubmitFlash(cache.anim);
    requestRender();
  });

  // ── model_select：刷新 + 闪烁 ──────────────────────────────────────

  pi.on("model_select", async (_event, ctx) => {
    cache.footer.modelName = ctx.model?.name ?? ctx.model?.id ?? "no model";
    cache.footer.providerName = ctx.model?.provider ?? "unknown";
    if (cache.welcome) {
      cache.welcome.modelName = cache.footer.modelName;
      cache.welcome.providerName = ctx.model?.provider ?? "unknown";
    }
    triggerModelFlash(cache.anim); // v2：单例化，不叠加
    requestRender();
  });

  pi.on("thinking_level_select", async (_event, _ctx) => {
    try {
      cache.footer.thinkingLevel = pi.getThinkingLevel();
    } catch {
      cache.footer.thinkingLevel = "off";
    }
    requestRender();
  });

  // ── tool_call：context 用量刷新 + mood 回落修复 ────────────────────

  pi.on("tool_call", async (_event, ctx) => {
    const usage = ctx.getContextUsage?.();
    const next = usage?.percent ?? null;
    if (
      next !== cache.footer.contextPercent ||
      usage?.tokens !== cache.footer.contextTokens
    ) {
      cache.footer.contextPercent = next;
      cache.footer.contextTokens = usage?.tokens ?? null;
      cache.footer.contextWindow = usage?.contextWindow ?? 0;

      // ★ mood 回落修复：按 context 用量**完整**决策 mood，而不是只升不降
      if (cache.anim) {
        const pct = cache.footer.contextPercent;
        // 仅在 agent 非主动 thinking 时才按 context 切 mood；
        // thinking 期间不被 context 覆盖（避免抖动）
        if (cache.workState !== "thinking") {
          if (pct !== null && pct >= 90) {
            cache.anim.petMood = "error";
          } else if (pct !== null && pct >= 70) {
            cache.anim.petMood = "worried";
          } else if (
            cache.anim.petMood === "worried" ||
            cache.anim.petMood === "error"
          ) {
            // 从 worried/error 回落
            cache.anim.petMood = "idle";
          }
          cache.anim.petMoodStartMs = Date.now();
        }
      }

      // 90% 一次性通知防抖
      if (
        cache.footer.contextPercent !== null &&
        cache.footer.contextPercent >= 90 &&
        !cache.warnedAt90
      ) {
        cache.warnedAt90 = true;
        try {
          ctx.ui.notify?.(
            `\u26A0 Context ${Math.round(cache.footer.contextPercent)}% full`,
            "warning",
          );
        } catch {}
      }
      if (
        cache.footer.contextPercent !== null &&
        cache.footer.contextPercent < 70
      ) {
        cache.warnedAt90 = false;
      }
      requestRender();
    }
  });

  // ── session_shutdown：清理 ─────────────────────────────────────────

  pi.on("session_shutdown", async (_event, _ctx) => {
    stopSpinner();
    cache.gitPoller?.stop();
    cache.gitPoller = null;
    if (cache.tickHandle) {
      cache.tickHandle.stop();
      cache.tickHandle = null;
    }
  });

  // 进程退出前清理
  process.on("exit", () => {
    stopSpinner();
    cache.gitPoller?.stop();
    if (cache.tickHandle) cache.tickHandle.stop();
  });
}
