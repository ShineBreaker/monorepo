;;; 说明书（可选）：给集合起名、分组、指定"添加"的默认落点。
(guix-center-module
 (id 'software)
 (group 'config)
 (order 10)
 (title (zh-CN "软件") (en "Software"))
 (icon "package")
 (help "help.org")
 (attach-to 'config)
 (collections
  (list (packages (file "modules/packages/guix/desktop.scm")
                  (define '%desktop-packages)
                  (title (zh-CN "桌面应用"))
                  (default #true))))
 (settings
  (list (scalar (file "config.scm") (define '%system) (field 'host-name)
                (title (zh-CN "主机名")))
        (scalar (file "config.scm") (define '%system) (field 'timezone)
                (title (zh-CN "时区")) (options (list "UTC" "Asia/Shanghai")))
        (alist (file "modules/system/kernel.scm") (define '%sysctl)
               (title (zh-CN "内核参数")))
        (toggle (file "config.scm") (ref '%web-services)
                (title (zh-CN "Web 服务")))))
 (actions
  (list (action (id 'restart-mihomo) (title (zh-CN "重启 mihomo"))
                (command "herd" "-s" "/var/run/shepherd/socket" "restart" "mihomo-daemon")
                (privileged? #true) (confirm (zh-CN "会短暂中断代理")))))
 (status
  (list (status (id 'trusted-ifaces) (title (zh-CN "可信接口"))
                (command "nft" "-j" "list" "set" "inet" "filter" "trusted_ifaces")
                (privileged? #t) (parse json "$.nftables[0].set.elem")))))
