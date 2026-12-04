# W29 复合值内的机器查询呈现 — internal/config + GUI

## 背景

W28 只处理「字段值整体是 machine-ref/machine-required」。真机上更多机器查询嵌在复合值里：`(string-append "resume=" (machine-required 'swap-uuid))`、`(uuid (machine-required 'esp-uuid) 'fat)`、beesd gexp 里的引用、kernel-arguments append 里的 `(machine-required 'kernel-hardware-arguments)`。它们现在全 Opaque 只读，机器视图看不到这些键被谁消费。

## 范围（保守递进，不做全能解析）

### T1 复合值内的机器键探测（只读层）

字段值是任意复合形状时，递归扫描其中的 machine-ref/machine-required 调用，收集键名列表挂到 Field（如 `MachineRefsInComposite []string`，api.go 注释）。GUI 在这些字段行尾显示「引用机器键：swap-uuid」的只读标注，点击跳机器页。**不提供行内编辑**——复合值编辑仍走代码片段。

### T2 kernel-arguments 的 append 元素呈现

`%system-kernel-arguments` 集合现在是 strings kind（W24），其中 `(machine-required 'kernel-hardware-arguments)` 是 append 的一个切片。该切片在 UI 里显示为「机器档案提供，N 项」只读段（项数解析自档案），不参与逐条编辑/排序；其余切片正常。若实现复杂度高，降级为：整个集合标注「含机器档案切片」不改交互——在报告里说明选了哪档及理由。

### T3 测试 + 真机探针

testdata 复合值场景；真机探针验证 swap-uuid/esp-uuid 的引用标注出现。

## 验收

同 W28 命令组。分支 ShineBreaker/w29-composite-machineref，child worktree。
