;;; 控制台服务。
(define %system-console-services
  (list (service console-a-service-type)
        (service console-b-service-type)))

;;; 基础守护进程。
(define %system-base-daemons
  (list (service daemon-a-service-type)
        (service daemon-b-service-type)))
