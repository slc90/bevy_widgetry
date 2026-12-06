# bevy_widgetry file URI 链接支持设计

Agentelier Markdown 的链接需要支持网页地址和本地文件地址。当前 bevy_widgetry 的 OpenUrl 能力主要处理 HTTP / HTTPS；本次需要在保留网页链接行为的基础上，增加 `file://`，使本地文件可以交给 Windows 系统的默认关联程序打开。

## 支持范围

| URI Scheme | 行为                         |
| ---------- | ---------------------------- |
| `http://`  | 交给系统默认浏览器打开       |
| `https://` | 交给系统默认浏览器打开       |
| `file://`  | 交给系统默认文件关联程序打开 |
| 其他协议   | 不提供打开能力               |

其他协议仍可以作为普通文本信息显示，保留用户阅读、选择和复制目标地址的能力，但不能触发系统打开操作。

## 打开职责

```mermaid
flowchart TD
    Markdown["Agentelier Markdown 链接"] --> Widgetry["bevy_widgetry OpenUrl"]
    Widgetry --> Scheme{"URI Scheme"}
    Scheme -->|HTTP / HTTPS| Browser["系统默认浏览器"]
    Scheme -->|file| Associated["系统默认文件关联程序"]
    Scheme -->|其他| NoOpen["保留文本，不执行打开"]
```

Agentelier Markdown 负责链接文字的展示样式和用户点击入口；bevy_widgetry 负责通用的 URI 打开能力。`file://` 的处理属于 Widgetry Button 的 OpenUrl 职责，不在 Agentelier 中另建一套系统文件打开入口。

## 与现有行为的关系

现有 HTTP / HTTPS 打开能力保持不变。新增 `file://` 不意味着开放任意 URI 协议，也不改变不支持协议的行为：不支持的目标保留为可读、可选择、可复制的普通文本，不提供点击打开。

## 仍需确定的 URI 规则

支持 `file://` 的范围已经确定，但具体 URI 规则仍需在 Widgetry 设计中确定：

- Windows 本地路径与 file URI 之间的转换规则。
- 绝对路径与相对路径的处理范围。
- 百分号编码和特殊字符的处理。
- authority、UNC 路径及主机部分的处理方式。
- 校验失败时返回给调用方的错误语义。
