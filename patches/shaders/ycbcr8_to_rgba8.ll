source_filename = "/tmp/nm-ycbcr-convert-shader/ycbcr8_to_rgba8.ll"
target datalayout = "e-p:64:64:64-i1:8:8-i8:8:8-i16:16:16-i32:32:32-i64:64:64-f32:32:32-f64:64:64-v16:16:16-v24:32:32-v32:32:32-v48:64:64-v64:64:64-v96:128:128-v128:128:128-v192:256:256-v256:256:256-v512:512:512-v1024:1024:1024-n8:16:32"
target triple = "air64_v28-apple-macosx26.0.0"

define internal i32 @load_u8_p0(ptr addrspace(1) %src, i32 %p0_off, i32 %p0_bpr, i32 %x, i32 %y) alwaysinline {
  %row = mul i32 %y, %p0_bpr
  %xw = lshr i32 %x, 2
  %base = add i32 %p0_off, %row
  %idx = add i32 %base, %xw
  %idx64 = zext i32 %idx to i64
  %ptr = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %idx64
  %w = load i32, ptr addrspace(1) %ptr, align 4
  %lane = and i32 %x, 3
  %sh = shl i32 %lane, 3
  %sv = lshr i32 %w, %sh
  %b = and i32 %sv, 255
  ret i32 %b
}

define internal i32 @load_uv8_pair(ptr addrspace(1) %src, i32 %p1_off, i32 %p1_bpr, i32 %cx, i32 %cy) alwaysinline {
  %row = mul i32 %cy, %p1_bpr
  %cxw = lshr i32 %cx, 1
  %base = add i32 %p1_off, %row
  %idx = add i32 %base, %cxw
  %idx64 = zext i32 %idx to i64
  %ptr = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %idx64
  %w = load i32, ptr addrspace(1) %ptr, align 4
  %half = and i32 %cx, 1
  %sh = shl i32 %half, 4
  %sv = lshr i32 %w, %sh
  %pair = and i32 %sv, 65535
  ret i32 %pair
}

define internal i32 @clamp_u8(i32 %v) alwaysinline {
  %lt0 = icmp slt i32 %v, 0
  %c0 = select i1 %lt0, i32 0, i32 %v
  %gt255 = icmp sgt i32 %c0, 255
  %c1 = select i1 %gt255, i32 255, i32 %c0
  ret i32 %c1
}

define void @ycbcr8_to_rgba8(ptr addrspace(1) noundef readonly "air-buffer-no-alias" %src, ptr addrspace(1) noundef "air-buffer-no-alias" %dst, ptr addrspace(2) noundef readonly align 4 dereferenceable(64) "air-buffer-no-alias" %p, <2 x i32> noundef %gid) local_unnamed_addr {
entry:
  %pw = load i32, ptr addrspace(2) %p, align 4
  %ph_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 1
  %ph = load i32, ptr addrspace(2) %ph_p, align 4
  %p1w_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 6
  %p1w = load i32, ptr addrspace(2) %p1w_p, align 4
  %p1h_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 7
  %p1h = load i32, ptr addrspace(2) %p1h_p, align 4
  %x = extractelement <2 x i32> %gid, i64 0
  %y = extractelement <2 x i32> %gid, i64 1
  %inx = icmp ult i32 %x, %pw
  %iny = icmp ult i32 %y, %ph
  %vp1w = icmp ne i32 %p1w, 0
  %vp1h = icmp ne i32 %p1h, 0
  %in0 = and i1 %inx, %iny
  %in1 = and i1 %vp1w, %vp1h
  %in = and i1 %in0, %in1
  br i1 %in, label %body, label %done

body:
  %p0off_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 2
  %p0off = load i32, ptr addrspace(2) %p0off_p, align 4
  %p0bpr_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 3
  %p0bpr = load i32, ptr addrspace(2) %p0bpr_p, align 4
  %p1off_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 4
  %p1off = load i32, ptr addrspace(2) %p1off_p, align 4
  %p1bpr_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 5
  %p1bpr = load i32, ptr addrspace(2) %p1bpr_p, align 4
  %dbpr_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 8
  %dbpr = load i32, ptr addrspace(2) %dbpr_p, align 4
  %fl_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 9
  %fl = load i32, ptr addrspace(2) %fl_p, align 4
  %yoff_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 10
  %yoff = load i32, ptr addrspace(2) %yoff_p, align 4
  %cy_c_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 11
  %cy_c = load i32, ptr addrspace(2) %cy_c_p, align 4
  %crr_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 12
  %crr = load i32, ptr addrspace(2) %crr_p, align 4
  %cbg_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 13
  %cbg = load i32, ptr addrspace(2) %cbg_p, align 4
  %crg_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 14
  %crg = load i32, ptr addrspace(2) %crg_p, align 4
  %cbb_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 15
  %cbb = load i32, ptr addrspace(2) %cbb_p, align 4

  %subx_b = and i32 %fl, 1
  %subx = icmp ne i32 %subx_b, 0
  %suby_b = and i32 %fl, 2
  %suby = icmp ne i32 %suby_b, 0

  %p1wm1 = add i32 %p1w, -1
  %p1hm1 = add i32 %p1h, -1
  %xh = lshr i32 %x, 1
  %yh = lshr i32 %y, 1
  %cx0_raw = select i1 %subx, i32 %xh, i32 %x
  %cy0_raw = select i1 %suby, i32 %yh, i32 %y
  %cx0_gt = icmp uge i32 %cx0_raw, %p1w
  %cy0_gt = icmp uge i32 %cy0_raw, %p1h
  %cx0 = select i1 %cx0_gt, i32 %p1wm1, i32 %cx0_raw
  %cy0 = select i1 %cy0_gt, i32 %p1hm1, i32 %cy0_raw

  %xodd_b = and i32 %x, 1
  %xodd = icmp ne i32 %xodd_b, 0
  %cx0_p1 = add i32 %cx0, 1
  %cx_can_p1 = icmp ult i32 %cx0_p1, %p1w
  %cx_hi = select i1 %cx_can_p1, i32 %cx0_p1, i32 %cx0
  %cx_gt0 = icmp ugt i32 %cx0, 0
  %cx0_m1 = add i32 %cx0, -1
  %cx_lo = select i1 %cx_gt0, i32 %cx0_m1, i32 0
  %cx1_sub = select i1 %xodd, i32 %cx_hi, i32 %cx_lo
  %cx1 = select i1 %subx, i32 %cx1_sub, i32 %cx0

  %yodd_b = and i32 %y, 1
  %yodd = icmp ne i32 %yodd_b, 0
  %cy0_p1 = add i32 %cy0, 1
  %cy_can_p1 = icmp ult i32 %cy0_p1, %p1h
  %cy_hi = select i1 %cy_can_p1, i32 %cy0_p1, i32 %cy0
  %cy_gt0 = icmp ugt i32 %cy0, 0
  %cy0_m1 = add i32 %cy0, -1
  %cy_lo = select i1 %cy_gt0, i32 %cy0_m1, i32 0
  %cy1_sub = select i1 %yodd, i32 %cy_hi, i32 %cy_lo
  %cy1 = select i1 %suby, i32 %cy1_sub, i32 %cy0

  %uv00 = call i32 @load_uv8_pair(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx0, i32 %cy0)
  %uv01 = call i32 @load_uv8_pair(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx1, i32 %cy0)
  %uv10 = call i32 @load_uv8_pair(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx0, i32 %cy1)
  %uv11 = call i32 @load_uv8_pair(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx1, i32 %cy1)

  %u00 = and i32 %uv00, 255
  %v00 = lshr i32 %uv00, 8
  %u01 = and i32 %uv01, 255
  %v01 = lshr i32 %uv01, 8
  %u10 = and i32 %uv10, 255
  %v10 = lshr i32 %uv10, 8
  %u11 = and i32 %uv11, 255
  %v11 = lshr i32 %uv11, 8

  %subxy = and i1 %subx, %suby
  %u00_9 = mul i32 %u00, 9
  %u01_3 = mul i32 %u01, 3
  %u10_3 = mul i32 %u10, 3
  %us0 = add i32 %u00_9, %u01_3
  %us1 = add i32 %u10_3, %u11
  %us2 = add i32 %us0, %us1
  %us3 = add i32 %us2, 8
  %u_420 = lshr i32 %us3, 4

  %v00_9 = mul i32 %v00, 9
  %v01_3 = mul i32 %v01, 3
  %v10_3 = mul i32 %v10, 3
  %vs0 = add i32 %v00_9, %v01_3
  %vs1 = add i32 %v10_3, %v11
  %vs2 = add i32 %vs0, %vs1
  %vs3 = add i32 %vs2, 8
  %v_420 = lshr i32 %vs3, 4

  %u00_3 = mul i32 %u00, 3
  %ux0 = add i32 %u00_3, %u01
  %ux1 = add i32 %ux0, 2
  %u_422 = lshr i32 %ux1, 2

  %v00_3 = mul i32 %v00, 3
  %vx0 = add i32 %v00_3, %v01
  %vx1 = add i32 %vx0, 2
  %v_422 = lshr i32 %vx1, 2

  %u_non420 = select i1 %subx, i32 %u_422, i32 %u00
  %u_raw = select i1 %subxy, i32 %u_420, i32 %u_non420
  %v_non420 = select i1 %subx, i32 %v_422, i32 %v00
  %v_raw = select i1 %subxy, i32 %v_420, i32 %v_non420

  %y_raw = call i32 @load_u8_p0(ptr addrspace(1) %src, i32 %p0off, i32 %p0bpr, i32 %x, i32 %y)
  %yd = sub i32 %y_raw, %yoff
  %yv = mul i32 %cy_c, %yd
  %cb = sub i32 %u_raw, 128
  %cr = sub i32 %v_raw, 128

  %r_t = mul i32 %crr, %cr
  %r_a = add i32 %yv, %r_t
  %r_b = add i32 %r_a, 8192
  %r_s = ashr i32 %r_b, 14
  %r = call i32 @clamp_u8(i32 %r_s)

  %g_cb = mul i32 %cbg, %cb
  %g_cr = mul i32 %crg, %cr
  %g_0 = add i32 %yv, %g_cb
  %g_1 = add i32 %g_0, %g_cr
  %g_2 = add i32 %g_1, 8192
  %g_s = ashr i32 %g_2, 14
  %g = call i32 @clamp_u8(i32 %g_s)

  %b_t = mul i32 %cbb, %cb
  %b_a = add i32 %yv, %b_t
  %b_b = add i32 %b_a, 8192
  %b_s = ashr i32 %b_b, 14
  %b = call i32 @clamp_u8(i32 %b_s)

  %gsh = shl i32 %g, 8
  %bsh = shl i32 %b, 16
  %rg = or i32 %r, %gsh
  %rgb = or i32 %rg, %bsh
  %rgba = or i32 %rgb, -16777216

  %y64 = zext i32 %y to i64
  %x64 = zext i32 %x to i64
  %dbpr64 = zext i32 %dbpr to i64
  %drow = mul i64 %y64, %dbpr64
  %didx = add i64 %drow, %x64
  %dptr = getelementptr inbounds i32, ptr addrspace(1) %dst, i64 %didx
  store i32 %rgba, ptr addrspace(1) %dptr, align 4
  br label %done

done:
  ret void
}

!air.kernel = !{!0}
!air.compile_options = !{!6}
!0 = !{ptr @ycbcr8_to_rgba8, !1, !2}
!1 = !{}
!2 = !{!3, !4, !5, !7}
!3 = !{i32 0, !"air.buffer", !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 1, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"src"}
!4 = !{i32 1, !"air.buffer", !"air.location_index", i32 1, i32 1, !"air.read_write", !"air.address_space", i32 1, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"dst"}
!5 = !{i32 2, !"air.buffer", !"air.buffer_size", i32 64, !"air.location_index", i32 2, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"p"}
!6 = !{!"air.compile.denorms_disable"}
!7 = !{i32 3, !"air.thread_position_in_grid", !"air.arg_type_name", !"uint2", !"air.arg_name", !"gid"}
