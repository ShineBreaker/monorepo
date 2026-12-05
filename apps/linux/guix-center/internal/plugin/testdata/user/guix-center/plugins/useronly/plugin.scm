(guix-center-plugin
 (id 'useronly)
 (version 1)
 (title (zh-CN "只在用户层"))
 (page (order 50))
 (scan (exec "scan"))
 (actions (list (action (id 'noop) (title (zh-CN "空动作")) (exec "noop")))))
