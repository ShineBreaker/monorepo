// dsh-atelier, browser half: this plugin's settings page on the Plugins page.
// Hand-written in the client module system's lazy-CJS factory format (the
// format DSH's own tsdown preset emits), so the package needs no build step.
//
// It edits the volatile Config fields of the `atelier` profile entry
// (defaultBackend, subagentAgent, subagentModel) through the Host's settings
// form; the Host validates and persists them and the plugin reads them live.
window.__ModuleLoader__.load({
	id: "dsh-atelier",
	factory: (require) => {
		var module = { exports: {} };
		var exports = module.exports;
		Object.defineProperty(exports, Symbol.toStringTag, { value: "Module" });
		const { createElement: h, useEffect, useId, useState } = require("react");
		const { SettingsForm, SettingsFormModel, settingsTextField } = require("@deepseek-ai/dsh-client-ui-primitives/client");

		/** Dictionary namespace owned by this page. */
		const NS = "atelierSettings";
		/** Settings namespace: this plugin's profile entry id. */
		const SETTINGS = "atelier";
		/** Plugins page key of this bundle: its package name. */
		const BUNDLE = "dsh-atelier";
		const FALLBACK_BACKENDS = [{ id: "herdr", available: true }, { id: "nex", available: false }];
		const FALLBACK_AGENTS = ["pi", "claude", "codex", "opencode", "omp", "amp", "agy", "gemini", "goose"].map((id) => ({ id, available: true }));

		const en = {
			backend: "Default backend",
			agent: "Agent",
			model: "Model",
			notInstalled: "not installed",
			modelPlaceholder: "Default (no --model)",
			unavailable: "This profile doesn't expose atelier settings.",
			readOnly: "This profile's configuration is read-only.",
			saveFailed: "Couldn't save. Try again.",
			save: "Save",
			saving: "Saving…",
		};
		const zh = {
			backend: "默认后端",
			agent: "Agent",
			model: "模型",
			notInstalled: "未安装",
			modelPlaceholder: "默认（不传 --model）",
			unavailable: "当前 profile 没有暴露 atelier 的设置。",
			readOnly: "当前 profile 的配置是只读的。",
			saveFailed: "保存失败，请重试。",
			save: "保存",
			saving: "保存中…",
		};

		const css = {
			field: { display: "flex", flexDirection: "column", gap: "6px", padding: "8px 0", maxWidth: "420px" },
			label: { fontSize: "13px", fontWeight: "600", color: "var(--dsw-alias-label-primary)" },
			control: {
				height: "34px", padding: "0 10px", width: "100%", boxSizing: "border-box",
				border: "0.5px solid var(--dsw-alias-border-l4)", borderRadius: "var(--dsw-radius-md)",
				background: "var(--dsw-alias-bg-layer-3)", color: "var(--dsw-alias-label-primary)",
				font: "inherit", fontSize: "13px",
			},
		};

		/** Staged edits of the three settings over the Host's form for this profile entry. */
		function settingsForm(scope) {
			const form = new SettingsFormModel(scope, [
				settingsTextField("defaultBackend"),
				settingsTextField("subagentAgent"),
				settingsTextField("subagentModel"),
			]);
			const store = form.bind(() => ({
				...form.shell(),
				defaultBackend: form.field("defaultBackend"),
				subagentAgent: form.field("subagentAgent"),
				subagentModel: form.field("subagentModel"),
			}));
			return { face: { hooks: { atelierForm: store }, ...form.actions() }, dispose: () => { form.dispose(); } };
		}

		/** The page: default backend, subagent agent, subagent model. */
		function SettingsPage(props) {
			const t = props.t;
			const state = props.useAtelierForm((snapshot) => snapshot);
			const id = useId();
			const [options, setOptions] = useState(null);
			useEffect(() => {
				let alive = true;
				fetch("api/atelier.options")
					.then((r) => (r.ok ? r.json() : null))
					.then((value) => { if (alive && value) setOptions(value); })
					.catch(() => {});
				return () => { alive = false; };
			}, []);
			const disabled = !state.writable || state.saving;
			const backends = Array.isArray(options?.backends) && options.backends.length ? options.backends : FALLBACK_BACKENDS;
			const agents = Array.isArray(options?.agents) && options.agents.length ? options.agents : FALLBACK_AGENTS;
			const backendValue = state.defaultBackend.text || "herdr";
			const agentValue = state.subagentAgent.text || "pi";
			const agentIds = Array.from(new Set([...agents.map((a) => a.id), agentValue]));
			const availableOf = (list, want) => list.find((a) => a.id === want)?.available !== false;
			const models = (options?.models && Array.isArray(options.models[agentValue])) ? options.models[agentValue] : [];
			const modelListId = `${id}-models`;

			return h(SettingsForm, {
				labels: {
					unavailable: t("unavailable"), readOnly: t("readOnly"), saveFailed: t("saveFailed"),
					save: t("save"), saving: t("saving"),
				},
				state,
				onSave: props.save,
				onDiscard: props.discard,
			},
				h("div", { style: css.field },
					h("label", { htmlFor: `${id}-backend`, style: css.label }, t("backend")),
					h("select", {
						id: `${id}-backend`, value: backendValue, disabled, style: css.control,
						onChange: (event) => { props.edit("defaultBackend", event.target.value); },
					}, backends.map((b) => h("option", { key: b.id, value: b.id },
						b.id + (b.available === false ? ` · ${t("notInstalled")}` : "")))),
				),
				h("div", { style: css.field },
					h("label", { htmlFor: `${id}-agent`, style: css.label }, t("agent")),
					h("select", {
						id: `${id}-agent`, value: agentValue, disabled, style: css.control,
						onChange: (event) => { props.edit("subagentAgent", event.target.value); },
					}, agentIds.map((agentId) => h("option", { key: agentId, value: agentId },
						agentId + (availableOf(agents, agentId) ? "" : ` · ${t("notInstalled")}`)))),
				),
				h("div", { style: css.field },
					h("label", { htmlFor: `${id}-model`, style: css.label }, t("model")),
					h("input", {
						id: `${id}-model`, type: "text", list: models.length ? modelListId : undefined,
						value: state.subagentModel.text || "", disabled, style: css.control,
						placeholder: t("modelPlaceholder"),
						onChange: (event) => { props.edit("subagentModel", event.target.value); },
					}),
					models.length
						? h("datalist", { id: modelListId }, models.map((model) => h("option", { key: model, value: model })))
						: null,
				),
			);
		}

		const inject = ["slots", "locale", "configForms"];

		/** Register the dictionaries and, while the Host serves the namespace, the form on the bundle's page. */
		function apply(ctx) {
			ctx.effect(() => ctx.locale.register(NS, { en, zh }), "atelier: dictionaries");
			const form = settingsForm(ctx.configForms.get(SETTINGS));
			ctx.effect(() => () => { form.dispose(); }, "atelier: settings form");
			ctx.effect(() => ctx.configForms.whileServed([SETTINGS], () => ctx.slots.inject("plugins.bundle.config", () => ctx.slots.register({
				name: "plugins.bundle.config",
				key: BUNDLE,
				locale: NS,
				inject: () => form.face,
			}, SettingsPage))), "atelier: settings page");
		}

		exports.apply = apply;
		exports.inject = inject;
		return module.exports;
	},
});
