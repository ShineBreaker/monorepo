;;; 机器事实键值表：条目注释的测试夹具。
(define-module (modules system facts))

;; 磁盘拓扑事实表。
;; 装机与救急脚本都按这些值定位设备。
(define-public %machine-facts
  (list
    ;; ESP 的 vfat 短 UUID。
    ;; 本机 /dev/nvme0n1p1。
    (esp-uuid . "9699-52A2")
    ;; 明文 swap 分区 UUID，休眠镜像写在这里。
    (swap-uuid . "169557cc-00a4")
    (btrfs-label . "Linux")))

;; 内核参数。
;; 顺序有语义。
(define-public %fact-args
  (list
    ;; 休眠恢复位置。
    "resume=/dev/mapper/swap"
    "quiet"))
