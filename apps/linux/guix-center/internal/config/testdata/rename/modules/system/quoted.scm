;;; 引用纪律夹具：引号数据、quasiquote 数据、gexp 模板与局部遮蔽。
(define %quoted-refs
  (list '%web-services
        `(%web-services ,%web-services)
        #~(list %web-services #$%web-services)
        (let ((%web-services 1)) %web-services)
        %web-services))
