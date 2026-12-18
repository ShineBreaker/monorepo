;;; 同一个符号定义两次：load 顺序里后定义的覆盖先定义的。
(define %dup-services
  (list (service dup-a-service-type)))

(define %pick-services
  (list (service pick-module-service-type)))
