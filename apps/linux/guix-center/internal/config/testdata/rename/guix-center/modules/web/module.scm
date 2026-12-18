;;; 说明书夹具：define 条目是引用点，普通引号数据不在这里。
(guix-center-module
 (id 'web)
 (group 'config)
 (order 20)
 (title (zh-CN "Web"))
 (icon "server")
 (attach-to 'section)
 (collections
  (list (services (file "modules/system/web.scm")
                  (define '%web-services)
                  (title (zh-CN "Web 服务"))))))
