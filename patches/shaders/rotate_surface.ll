source_filename = "/tmp/nm-rotate-surface-shader/rotate_surface.ll"
target datalayout = "e-p:64:64:64-i1:8:8-i8:8:8-i16:16:16-i32:32:32-i64:64:64-f32:32:32-f64:64:64-v16:16:16-v24:32:32-v32:32:32-v48:64:64-v64:64:64-v96:128:128-v128:128:128-v192:256:256-v256:256:256-v512:512:512-v1024:1024:1024-n8:16:32"
target triple = "air64_v28-apple-macosx26.0.0"

@tile = internal addrspace(3) global [272 x i32] undef, align 4

declare void @air.wg.barrier(i32, i32, i32) convergent nounwind

define void @rotate_surface(ptr addrspace(1) noundef readonly "air-buffer-no-alias" %src, ptr addrspace(1) noundef "air-buffer-no-alias" %dst, ptr addrspace(2) noundef readonly align 4 dereferenceable(32) "air-buffer-no-alias" %p, <2 x i32> noundef %gid, <2 x i32> noundef %tgid, <2 x i32> noundef %tid) local_unnamed_addr {
entry:
  %w = load i32, ptr addrspace(2) %p, align 4
  %ph = getelementptr inbounds i32, ptr addrspace(2) %p, i64 1
  %h = load i32, ptr addrspace(2) %ph, align 4
  %pls = getelementptr inbounds i32, ptr addrspace(2) %p, i64 2
  %lstride = load i32, ptr addrspace(2) %pls, align 4
  %pss = getelementptr inbounds i32, ptr addrspace(2) %p, i64 3
  %sstride = load i32, ptr addrspace(2) %pss, align 4
  %prot = getelementptr inbounds i32, ptr addrspace(2) %p, i64 4
  %rot = load i32, ptr addrspace(2) %prot, align 4
  %pdir = getelementptr inbounds i32, ptr addrspace(2) %p, i64 5
  %dir = load i32, ptr addrspace(2) %pdir, align 4
  %pwpt = getelementptr inbounds i32, ptr addrspace(2) %p, i64 6
  %wpt = load i32, ptr addrspace(2) %pwpt, align 4
  %poff = getelementptr inbounds i32, ptr addrspace(2) %p, i64 7
  %poff_w = load i32, ptr addrspace(2) %poff, align 4
  %is_store = icmp eq i32 %dir, 0
  %is_wpt1 = icmp eq i32 %wpt, 1
  %is_r1_u = icmp eq i32 %rot, 1
  %is_r3_u = icmp eq i32 %rot, 3
  %is_r13 = or i1 %is_r1_u, %is_r3_u
  %fast_ab = and i1 %is_store, %is_wpt1
  %use_fast = and i1 %fast_ab, %is_r13
  br i1 %use_fast, label %fast_load, label %scalar_entry

fast_load:
  %tgx = extractelement <2 x i32> %tgid, i64 0
  %tgy = extractelement <2 x i32> %tgid, i64 1
  %lx_t = extractelement <2 x i32> %tid, i64 0
  %ly_t = extractelement <2 x i32> %tid, i64 1
  %bx = shl i32 %tgx, 4
  %by = shl i32 %tgy, 4
  %gx = add i32 %bx, %lx_t
  %gy = add i32 %by, %ly_t
  %g_inx = icmp ult i32 %gx, %w
  %g_iny = icmp ult i32 %gy, %h
  %g_in = and i1 %g_inx, %g_iny
  br i1 %g_in, label %fast_do_load, label %fast_sync

fast_do_load:
  %gx64 = zext i32 %gx to i64
  %gy64 = zext i32 %gy to i64
  %fls64 = zext i32 %lstride to i64
  %flrow = mul i64 %gy64, %fls64
  %flidx = add i64 %flrow, %gx64
  %fsp = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %flidx
  %fv = load i32, ptr addrspace(1) %fsp, align 4
  %ly17 = mul i32 %ly_t, 17
  %tl_idx = add i32 %ly17, %lx_t
  %tl_idx64 = zext i32 %tl_idx to i64
  %tl_ptr = getelementptr inbounds [272 x i32], ptr addrspace(3) @tile, i64 0, i64 %tl_idx64
  store i32 %fv, ptr addrspace(3) %tl_ptr, align 4
  br label %fast_sync

fast_sync:
  call void @air.wg.barrier(i32 2, i32 4, i32 1)
  %tx_in = add i32 %bx, %ly_t
  %ty_in = add i32 %by, %lx_t
  %t_inx = icmp ult i32 %tx_in, %w
  %t_iny = icmp ult i32 %ty_in, %h
  %t_in = and i1 %t_inx, %t_iny
  br i1 %t_in, label %fast_do_store, label %done

fast_do_store:
  %lx17 = mul i32 %lx_t, 17
  %tr_idx = add i32 %lx17, %ly_t
  %tr_idx64 = zext i32 %tr_idx to i64
  %tr_ptr = getelementptr inbounds [272 x i32], ptr addrspace(3) @tile, i64 0, i64 %tr_idx64
  %tv = load i32, ptr addrspace(3) %tr_ptr, align 4
  %fwm1 = add i32 %w, -1
  %fhm1 = add i32 %h, -1
  %fsx_r1 = sub i32 %fhm1, %ty_in
  %fsy_r3 = sub i32 %fwm1, %tx_in
  %fsx = select i1 %is_r3_u, i32 %ty_in, i32 %fsx_r1
  %fsy = select i1 %is_r3_u, i32 %fsy_r3, i32 %tx_in
  %fsx64 = zext i32 %fsx to i64
  %fsy64 = zext i32 %fsy to i64
  %fss64 = zext i32 %sstride to i64
  %fpoff64 = zext i32 %poff_w to i64
  %fsrow = mul i64 %fsy64, %fss64
  %fsrel = add i64 %fsrow, %fsx64
  %fsidx = add i64 %fpoff64, %fsrel
  %fdp = getelementptr inbounds i32, ptr addrspace(1) %dst, i64 %fsidx
  store i32 %tv, ptr addrspace(1) %fdp, align 4
  br label %done

scalar_entry:
  %x = extractelement <2 x i32> %gid, i64 0
  %y = extractelement <2 x i32> %gid, i64 1
  %inx = icmp ult i32 %x, %w
  %iny = icmp ult i32 %y, %h
  %in = and i1 %inx, %iny
  br i1 %in, label %body, label %done

body:
  %wm1 = add i32 %w, -1
  %hm1 = add i32 %h, -1
  %wm1_x = sub i32 %wm1, %x
  %hm1_y = sub i32 %hm1, %y
  %is_r1 = icmp eq i32 %rot, 1
  %is_r2 = icmp eq i32 %rot, 2
  %is_r3 = icmp eq i32 %rot, 3
  %is_load = icmp ne i32 %dir, 0
  %sx_4 = select i1 %is_load, i32 %y, i32 %hm1_y
  %sx_3 = select i1 %is_r3, i32 %y, i32 %sx_4
  %sx_2 = select i1 %is_r2, i32 %wm1_x, i32 %sx_3
  %sx = select i1 %is_r1, i32 %hm1_y, i32 %sx_2
  %sy_3 = select i1 %is_r3, i32 %wm1_x, i32 %x
  %sy_2 = select i1 %is_r2, i32 %hm1_y, i32 %sy_3
  %sy = select i1 %is_r1, i32 %x, i32 %sy_2
  %x64 = zext i32 %x to i64
  %y64 = zext i32 %y to i64
  %sx64 = zext i32 %sx to i64
  %sy64 = zext i32 %sy to i64
  %ls64 = zext i32 %lstride to i64
  %ss64 = zext i32 %sstride to i64
  %wpt64 = zext i32 %wpt to i64
  %poff64 = zext i32 %poff_w to i64
  %lrow = mul i64 %y64, %ls64
  %lx = mul i64 %x64, %wpt64
  %lidx = add i64 %lrow, %lx
  %srow = mul i64 %sy64, %ss64
  %sxw = mul i64 %sx64, %wpt64
  %srel = add i64 %srow, %sxw
  %sidx = add i64 %poff64, %srel
  %ridx = select i1 %is_load, i64 %sidx, i64 %lidx
  %widx = select i1 %is_load, i64 %lidx, i64 %sidx
  %sp0 = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %ridx
  %v0 = load i32, ptr addrspace(1) %sp0, align 4
  %dp0 = getelementptr inbounds i32, ptr addrspace(1) %dst, i64 %widx
  store i32 %v0, ptr addrspace(1) %dp0, align 4
  %has2 = icmp ugt i32 %wpt, 1
  br i1 %has2, label %word1, label %done

word1:
  %ridx1 = add i64 %ridx, 1
  %widx1 = add i64 %widx, 1
  %sp1 = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %ridx1
  %v1 = load i32, ptr addrspace(1) %sp1, align 4
  %dp1 = getelementptr inbounds i32, ptr addrspace(1) %dst, i64 %widx1
  store i32 %v1, ptr addrspace(1) %dp1, align 4
  br label %done

done:
  ret void
}

!air.kernel = !{!0}
!air.compile_options = !{!6}
!0 = !{ptr @rotate_surface, !1, !2}
!1 = !{}
!2 = !{!3, !4, !5, !7, !8, !9}
!3 = !{i32 0, !"air.buffer", !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 1, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"src"}
!4 = !{i32 1, !"air.buffer", !"air.location_index", i32 1, i32 1, !"air.read_write", !"air.address_space", i32 1, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"dst"}
!5 = !{i32 2, !"air.buffer", !"air.buffer_size", i32 32, !"air.location_index", i32 2, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"p"}
!6 = !{!"air.compile.denorms_disable"}
!7 = !{i32 3, !"air.thread_position_in_grid", !"air.arg_type_name", !"uint2", !"air.arg_name", !"gid"}
!8 = !{i32 4, !"air.threadgroup_position_in_grid", !"air.arg_type_name", !"uint2", !"air.arg_name", !"tgid"}
!9 = !{i32 5, !"air.thread_position_in_threadgroup", !"air.arg_type_name", !"uint2", !"air.arg_name", !"tid"}
