source_filename = "/tmp/nm-ycbcr-convert-shader/ycbcr10_to_rgba16f.ll"
target datalayout = "e-p:64:64:64-i1:8:8-i8:8:8-i16:16:16-i32:32:32-i64:64:64-f32:32:32-f64:64:64-v16:16:16-v24:32:32-v32:32:32-v48:64:64-v64:64:64-v96:128:128-v128:128:128-v192:256:256-v256:256:256-v512:512:512-v1024:1024:1024-n8:16:32"
target triple = "air64_v28-apple-macosx26.0.0"

declare float @llvm.log2.f32(float) nounwind readnone
declare float @llvm.exp2.f32(float) nounwind readnone

define internal i32 @load_p010_y(ptr addrspace(1) %src, i32 %p0_off, i32 %p0_bpr, i32 %x, i32 %y) alwaysinline {
  %row = mul i32 %y, %p0_bpr
  %xw = lshr i32 %x, 1
  %base = add i32 %p0_off, %row
  %idx = add i32 %base, %xw
  %idx64 = zext i32 %idx to i64
  %ptr = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %idx64
  %w = load i32, ptr addrspace(1) %ptr, align 4
  %half = and i32 %x, 1
  %sh = shl i32 %half, 4
  %sv = lshr i32 %w, %sh
  %y16 = and i32 %sv, 65535
  %y10 = lshr i32 %y16, 6
  ret i32 %y10
}

define internal i32 @load_p010_uv(ptr addrspace(1) %src, i32 %p1_off, i32 %p1_bpr, i32 %cx, i32 %cy) alwaysinline {
  %row = mul i32 %cy, %p1_bpr
  %base = add i32 %p1_off, %row
  %idx = add i32 %base, %cx
  %idx64 = zext i32 %idx to i64
  %ptr = getelementptr inbounds i32, ptr addrspace(1) %src, i64 %idx64
  %w = load i32, ptr addrspace(1) %ptr, align 4
  ret i32 %w
}

define internal i32 @finish_ch_f16(float %v, i1 %apply_srgb) alwaysinline {
  %le0 = fcmp ole float %v, 0.0
  %ge1 = fcmp oge float %v, 1.0
  %c0 = select i1 %le0, float 0.0, float %v
  %vc = select i1 %ge1, float 1.0, float %c0

  %lin_lo = fmul float %vc, 0x3fb3d07220000000
  %add = fadd float %vc, 0x3fac28f5c0000000
  %div = fdiv float %add, 0x3ff0e147a0000000
  %safe_lo = fcmp ogt float %div, 0x3f1a36e2e0000000
  %safe_div = select i1 %safe_lo, float %div, float 0x3f1a36e2e0000000
  %lg = call float @llvm.log2.f32(float %safe_div)
  %mul = fmul float %lg, 0x4003333340000000
  %lin_hi = call float @llvm.exp2.f32(float %mul)
  %is_lo = fcmp ole float %vc, 0x3fa4b5dcc0000000
  %lin = select i1 %is_lo, float %lin_lo, float %lin_hi

  %out_f = select i1 %apply_srgb, float %lin, float %vc
  %h = fptrunc float %out_f to half
  %hi = bitcast half %h to i16
  %hu = zext i16 %hi to i32
  ret i32 %hu
}

define void @ycbcr10_to_rgba16f(ptr addrspace(1) noundef readonly "air-buffer-no-alias" %src, ptr addrspace(1) noundef "air-buffer-no-alias" %dst, ptr addrspace(2) noundef readonly align 4 dereferenceable(64) "air-buffer-no-alias" %p, <2 x i32> noundef %gid) local_unnamed_addr {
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
  %crr_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 10
  %crr = load float, ptr addrspace(2) %crr_p, align 4
  %cbg_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 11
  %cbg = load float, ptr addrspace(2) %cbg_p, align 4
  %crg_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 12
  %crg = load float, ptr addrspace(2) %crg_p, align 4
  %cbb_p = getelementptr inbounds i32, ptr addrspace(2) %p, i64 13
  %cbb = load float, ptr addrspace(2) %cbb_p, align 4

  %subx_b = and i32 %fl, 1
  %subx = icmp ne i32 %subx_b, 0
  %suby_b = and i32 %fl, 2
  %suby = icmp ne i32 %suby_b, 0
  %srgb_b = and i32 %fl, 4
  %apply_srgb = icmp ne i32 %srgb_b, 0
  %full_b = and i32 %fl, 8
  %is_full = icmp ne i32 %full_b, 0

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

  %uv00 = call i32 @load_p010_uv(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx0, i32 %cy0)
  %uv01 = call i32 @load_p010_uv(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx1, i32 %cy0)
  %uv10 = call i32 @load_p010_uv(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx0, i32 %cy1)
  %uv11 = call i32 @load_p010_uv(ptr addrspace(1) %src, i32 %p1off, i32 %p1bpr, i32 %cx1, i32 %cy1)

  %u00_16 = and i32 %uv00, 65535
  %u00 = lshr i32 %u00_16, 6
  %v00 = lshr i32 %uv00, 22
  %u01_16 = and i32 %uv01, 65535
  %u01 = lshr i32 %u01_16, 6
  %v01 = lshr i32 %uv01, 22
  %u10_16 = and i32 %uv10, 65535
  %u10 = lshr i32 %u10_16, 6
  %v10 = lshr i32 %uv10, 22
  %u11_16 = and i32 %uv11, 65535
  %u11 = lshr i32 %u11_16, 6
  %v11 = lshr i32 %uv11, 22

  %subxy = and i1 %subx, %suby
  %u00_9 = mul i32 %u00, 9
  %u01_3 = mul i32 %u01, 3
  %u10_3 = mul i32 %u10, 3
  %us0 = add i32 %u00_9, %u01_3
  %us1 = add i32 %u10_3, %u11
  %us_sum = add i32 %us0, %us1
  %us_f = uitofp i32 %us_sum to float
  %u_420 = fmul float %us_f, 0.0625

  %v00_9 = mul i32 %v00, 9
  %v01_3 = mul i32 %v01, 3
  %v10_3 = mul i32 %v10, 3
  %vs0 = add i32 %v00_9, %v01_3
  %vs1 = add i32 %v10_3, %v11
  %vs_sum = add i32 %vs0, %vs1
  %vs_f = uitofp i32 %vs_sum to float
  %v_420 = fmul float %vs_f, 0.0625

  %u00_3 = mul i32 %u00, 3
  %ux_sum = add i32 %u00_3, %u01
  %ux_f = uitofp i32 %ux_sum to float
  %u_422 = fmul float %ux_f, 0.25

  %v00_3 = mul i32 %v00, 3
  %vx_sum = add i32 %v00_3, %v01
  %vx_f = uitofp i32 %vx_sum to float
  %v_422 = fmul float %vx_f, 0.25

  %u00_f = uitofp i32 %u00 to float
  %v00_f = uitofp i32 %v00 to float
  %u_non420 = select i1 %subx, float %u_422, float %u00_f
  %cb10 = select i1 %subxy, float %u_420, float %u_non420
  %v_non420 = select i1 %subx, float %v_422, float %v00_f
  %cr10 = select i1 %subxy, float %v_420, float %v_non420

  %y10 = call i32 @load_p010_y(ptr addrspace(1) %src, i32 %p0off, i32 %p0bpr, i32 %x, i32 %y)
  %y10_f = uitofp i32 %y10 to float
  %y_off = select i1 %is_full, float 0.0, float 64.0
  %y_scale = select i1 %is_full, float 1023.0, float 876.0
  %c_scale = select i1 %is_full, float 1023.0, float 896.0
  %y_sub = fsub float %y10_f, %y_off
  %yf = fdiv float %y_sub, %y_scale
  %cb_sub = fsub float %cb10, 512.0
  %cr_sub = fsub float %cr10, 512.0
  %cbf = fdiv float %cb_sub, %c_scale
  %crf = fdiv float %cr_sub, %c_scale

  %r_t = fmul float %crr, %crf
  %rf = fadd float %yf, %r_t
  %g_cb = fmul float %cbg, %cbf
  %g_cr = fmul float %crg, %crf
  %g_0 = fadd float %yf, %g_cb
  %gf = fadd float %g_0, %g_cr
  %b_t = fmul float %cbb, %cbf
  %bf = fadd float %yf, %b_t

  %rh = call i32 @finish_ch_f16(float %rf, i1 %apply_srgb)
  %gh = call i32 @finish_ch_f16(float %gf, i1 %apply_srgb)
  %bh = call i32 @finish_ch_f16(float %bf, i1 %apply_srgb)

  %gh_sh = shl i32 %gh, 16
  %rg_w = or i32 %rh, %gh_sh
  %ba_w = or i32 %bh, 1006632960

  %y64 = zext i32 %y to i64
  %x64 = zext i32 %x to i64
  %dbpr64 = zext i32 %dbpr to i64
  %drow = mul i64 %y64, %dbpr64
  %x2 = shl i64 %x64, 1
  %didx0 = add i64 %drow, %x2
  %didx1 = add i64 %didx0, 1
  %dptr0 = getelementptr inbounds i32, ptr addrspace(1) %dst, i64 %didx0
  %dptr1 = getelementptr inbounds i32, ptr addrspace(1) %dst, i64 %didx1
  store i32 %rg_w, ptr addrspace(1) %dptr0, align 4
  store i32 %ba_w, ptr addrspace(1) %dptr1, align 4
  br label %done

done:
  ret void
}

!air.kernel = !{!0}
!air.compile_options = !{!6}
!0 = !{ptr @ycbcr10_to_rgba16f, !1, !2}
!1 = !{}
!2 = !{!3, !4, !5, !7}
!3 = !{i32 0, !"air.buffer", !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 1, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"src"}
!4 = !{i32 1, !"air.buffer", !"air.location_index", i32 1, i32 1, !"air.read_write", !"air.address_space", i32 1, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"dst"}
!5 = !{i32 2, !"air.buffer", !"air.buffer_size", i32 64, !"air.location_index", i32 2, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_size", i32 4, !"air.arg_type_align_size", i32 4, !"air.arg_type_name", !"uint", !"air.arg_name", !"p"}
!6 = !{!"air.compile.denorms_disable"}
!7 = !{i32 3, !"air.thread_position_in_grid", !"air.arg_type_name", !"uint2", !"air.arg_name", !"gid"}
