# dsh-glance 主窗口探针：只依赖 GTK 与 GLib 导出的符号，不需要调试符号。
#   guix shell gdb -- gdb -q -batch -p "$(pidof dsh-glance)" -x "$(git rev-parse --show-toplevel)/.agents/skills/debug-main-window/probe.gdb"
# 进入交互式 gdb 后也可以 source 本文件，再调用 dsh-windows、dsh-page。
# 库函数没有类型信息，所以每次调用都要写成函数指针转换。

# GTK 只能在主线程上调用。gdb 的 call 默认挑任意线程，在别的线程上调 GTK 会把新的事件源
# 挂到那个线程的主循环上，窗口从此不再刷新。
thread 1
set pagination off

# 从 $arg0 起在控件树里找第一个 GtkStack（主窗口的两页切换器），结果放进 $stack。
define dsh-find-stack
  set $stack = (void*)0
  set $walk = (void*)$arg0
  while $walk != 0 && $stack == 0
    set $walked = $walk
    set $walk = (void*)((void*(*)(void*))gtk_widget_get_next_sibling)($walked)
    if ((int(*)(void*, unsigned long))g_type_check_instance_is_a)($walked, ((unsigned long(*)(void))gtk_stack_get_type)())
      set $stack = $walked
    else
      if ((void*(*)(void*))gtk_widget_get_first_child)($walked) != 0
        dsh-find-stack ((void*(*)(void*))gtk_widget_get_first_child)($walked)
      end
    end
  end
end

# 列出每个顶层窗口：可见、已 realize、surface、帧计数、可见页。
# frames 不动而窗口可见：合成器没有发帧回调（窗口在视图外），或者渲染树是空的。
define dsh-windows
  set $toplevels = ((void*(*)(void))gtk_window_list_toplevels)()
  set $node = (void***)$toplevels
  while $node != 0
    set $window = $node[0]
    set $surface = ((void*(*)(void*))gtk_native_get_surface)($window)
    set $frames = -1
    if $surface != 0
      set $clock = ((void*(*)(void*))gdk_surface_get_frame_clock)($surface)
      if $clock != 0
        set $frames = ((long(*)(void*))gdk_frame_clock_get_frame_counter)($clock)
      end
    end
    dsh-find-stack $window
    set $page = (char*)"<no stack>"
    if $stack != 0
      set $page = (char*)((char*(*)(void*))gtk_stack_get_visible_child_name)($stack)
    end
    printf "window %p title=%s visible=%d realized=%d surface=%p frames=%ld page=%s\n", $window, (char*)((char*(*)(void*))gtk_window_get_title)($window), ((int(*)(void*))gtk_widget_get_visible)($window), ((int(*)(void*))gtk_widget_get_realized)($window), $surface, $frames, $page
    set $node = (void***)$node[1]
  end
  call ((void(*)(void*))g_list_free)($toplevels)
end

# dsh-page "web" 或 dsh-page "status"：把第一个顶层窗口切到这一页并请求重绘，再列出窗口。做实验用：
# 窗口没被合成器映射时，换成有内容的一页，看它是否立刻出现。
define dsh-page
  set $toplevels = ((void*(*)(void))gtk_window_list_toplevels)()
  set $window = (void*)0
  if $toplevels != 0
    set $window = ((void***)$toplevels)[0]
  end
  call ((void(*)(void*))g_list_free)($toplevels)
  if $window == 0
    echo no top-level window\n
  else
    dsh-find-stack $window
    if $stack == 0
      echo no GtkStack in this window\n
    else
      call ((void(*)(void*, const char*))gtk_stack_set_visible_child_name)($stack, $arg0)
      call ((void(*)(void*))gtk_widget_queue_draw)($window)
      dsh-windows
    end
  end
end

dsh-windows
