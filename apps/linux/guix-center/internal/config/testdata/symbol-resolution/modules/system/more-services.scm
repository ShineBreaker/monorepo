;;; 自引用：解析在第一次重复处中断，不算错误。
(define %self-services
  (append %self-services))
