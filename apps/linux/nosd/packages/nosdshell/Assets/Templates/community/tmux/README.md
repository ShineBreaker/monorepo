![tmux dark and light Material themes](https://raw.githubusercontent.com/noctalia-dev/community-templates/db1ae4b1fcab96dbe4d54949ea3948a365c75dd5/tmux/screenshot.png)

## Options

Inactive tabs use their own background by default. To make them inherit the status bar background, add this before the Noctalia `source-file` line in your tmux config:

```tmux
set -g @noctalia_inactive_tabs_use_background off
```
