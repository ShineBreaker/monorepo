;;; 说明书（可选）：给集合起名、分组、指定"添加"的默认落点。
(guix-center-module
 (id 'software)
 (group 'config)
 (order 10)
 (title (zh-CN "软件") (en "Software"))
 (icon "package")
 (collections
  (list (packages (file "modules/packages/guix/desktop.scm")
                  (define '%desktop-packages)
                  (title (zh-CN "桌面应用"))
                  (default #t)))))
