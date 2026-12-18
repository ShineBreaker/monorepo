;;; 排序夹具：两个分组、条目带注释。
(define-module (modules system svc))

;; 演示服务集合。
;; 排序测试用。
(define-public %demo-services
  (list
    ;; —— 网络 ——
    ;; zeta 的说明。
    (service zeta-service-type)
    (service alpha-service-type)
    ;; —— 桌面 ——
    ;; beta 的说明。
    ;; 第二行。
    (service beta-service-type)
    (service gamma-service-type)))

;; 无分组的包集合。
;; 排序测试用。
(define-public %demo-packages
  (specifications->packages
   '(;; zpkg 注释。
     "zpkg"
     "apkg"
     "mpkg")))
