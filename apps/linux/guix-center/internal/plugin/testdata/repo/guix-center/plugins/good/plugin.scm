;;; 测试插件：仓库层，遮蔽用户层同 id 插件。
(guix-center-plugin
 (id 'good)
 (version 1)
 (title (zh-CN "好插件") (en "Good plugin"))
 (icon "files")
 (page (order 20))
 (scan (exec "scan"))
 (actions
  (list (action (id 'deploy) (title (zh-CN "部署")) (exec "aktion"))
        (action (id 'retract) (title (zh-CN "撤出")) (exec "aktion")))))
