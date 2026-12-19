target triple = "arm64-apple-darwin27.3.0"

%t20 = type { ptr, ptr, i64, ptr, ptr, ptr, i32, ptr, ptr, ptr }
%t22 = type { ptr, i32 }
%t24 = type { i64, i64, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }
%t26 = type { ptr, i32, i32 }
%t28 = type { ptr, i32 }
%t30 = type { ptr, i32, i32 }
%t33 = type { ptr, i32 }
%t46 = type { ptr, i32 }
declare void @tuzo_release(ptr)

@"TUZO_CLASS_$_ChildCounter" = global %t20 { ptr @.g15, ptr @"TUZO_CLASS_$_Counter", i64 16, ptr @"TUZO_VTABLE_$_ChildCounter", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@.g1 = private unnamed_addr constant [6 x i8] c"\61\6C\6C\6F\63\00"
@__tuzo_sel_alloc = internal global %t22 { ptr @.g1, i32 -1162757354 }
@.g3 = private unnamed_addr constant [5 x i8] c"\69\6E\69\74\00"
@__tuzo_sel_init = internal global %t22 { ptr @.g3, i32 380752755 }
@.g5 = private unnamed_addr constant [11 x i8] c"\61\64\76\61\6E\63\65\42\79\3A\00"
@__tuzo_sel_advanceBy_ = internal global %t22 { ptr @.g5, i32 -25878158 }
@.g7 = private unnamed_addr constant [10 x i8] c"\72\65\61\64\56\61\6C\75\65\00"
@__tuzo_sel_readValue = internal global %t22 { ptr @.g7, i32 226462570 }
@.g9 = private unnamed_addr constant [42 x i8] c"\73\6B\69\70\70\65\64\3D\25\64\20\61\64\76\61\6E\63\65\64\3D\25\64\20\66\69\6E\61\6C\3D\25\64\20\63\61\6C\6C\73\3D\25\64\0A\00"
@"TUZO_CLASS_$_Counter" = global %t20 { ptr @.g12, ptr @"TUZO_CLASS_$_NPObject", i64 16, ptr @"TUZO_VTABLE_$_Counter", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@"TUZO_VTABLE_$_Counter" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Counter$IM_readValue$A_0" }
@.g12 = private unnamed_addr constant [8 x i8] c"\43\6F\75\6E\74\65\72\00"
@"TUZO_CLASS_$_NPObject" = external global %t20
@"TUZO_VTABLE_$_ChildCounter" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Counter$IM_readValue$A_0" }
@.g15 = private unnamed_addr constant [13 x i8] c"\43\68\69\6C\64\43\6F\75\6E\74\65\72\00"

define internal i32 @"CL_Counter$IM_advanceBy$A_1"(ptr %v105, [2 x i64] %a106, i32 %v107) {
bb0:
  %sp106 = alloca [2 x i64], align 8
  store [2 x i64] %a106, ptr %sp106, align 8
  %v106 = load %t22, ptr %sp106, align 8
  %v108 = getelementptr inbounds %t26, ptr %v105, i32 0, i32 2
  %v109 = load i32, ptr %v108, align 1
  %v110 = add nsw i32 %v109, %v107
  store i32 %v110, ptr %v108, align 1
  %v111 = getelementptr inbounds %t26, ptr %v105, i32 0, i32 2
  %v112 = load i32, ptr %v111, align 1
  ret i32 %v112
}

define internal i32 @"CL_Counter$IM_readValue$A_0"(ptr %v113, [2 x i64] %a114) {
bb0:
  %sp114 = alloca [2 x i64], align 8
  store [2 x i64] %a114, ptr %sp114, align 8
  %v114 = load %t22, ptr %sp114, align 8
  %v115 = getelementptr inbounds %t26, ptr %v113, i32 0, i32 2
  %v116 = load i32, ptr %v115, align 1
  ret i32 %v116
}

define i32 @main() {
bb0:
  %v0 = alloca ptr
  %v5 = alloca ptr
  %v22 = alloca ptr
  %v25 = alloca i32
  %v27 = alloca i32
  %v29 = alloca i32
  %v40 = alloca i32
  %v43 = alloca i32
  %v54 = alloca i32
  %v57 = alloca i32
  %v86 = alloca i1
  %v92 = alloca i1
  %v98 = alloca i1
  %ca0.16.a1 = alloca [2 x i64], align 8
  %ca1.10.a1 = alloca [2 x i64], align 8
  %ca4.6.a1 = alloca [2 x i64], align 8
  %ca7.6.a1 = alloca [2 x i64], align 8
  %ca13.0.a1 = alloca [2 x i64], align 8
  %ca14.0.a1 = alloca [2 x i64], align 8
  %v1 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_ChildCounter", i32 0
  %v2 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v3 = load %t22, ptr %v2, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.16.a1, align 8
  store %t22 %v3, ptr %ca0.16.a1, align 8
  %ca0.16.a1.v = load [2 x i64], ptr %ca0.16.a1, align 8
  %v4 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v1, [2 x i64] %ca0.16.a1.v)
  %v6 = inttoptr i64 0 to ptr
  %v7 = inttoptr i64 0 to ptr
  %v8 = icmp eq ptr %v4, %v7
  br i1 %v8, label %bb2, label %bb1
bb1:
  %v9 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v10 = load %t22, ptr %v9, align 8
  %v11 = getelementptr inbounds %t33, ptr %v4, i32 0, i32 0
  %v12 = load ptr, ptr %v11, align 1
  %v13 = getelementptr inbounds %t20, ptr %v12, i32 0, i32 3
  %v14 = load ptr, ptr %v13, align 1
  %v15 = bitcast ptr %v14 to ptr
  %v16 = getelementptr inbounds %t24, ptr %v15, i32 0, i32 125
  %v17 = load ptr, ptr %v16, align 1
  %v18 = bitcast ptr %v17 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.10.a1, align 8
  store %t22 %v10, ptr %ca1.10.a1, align 8
  %ca1.10.a1.v = load [2 x i64], ptr %ca1.10.a1, align 8
  %v19 = call ptr %v18(ptr %v4, [2 x i64] %ca1.10.a1.v)
  store ptr %v19, ptr %v5, align 8
  br label %bb3
bb2:
  store ptr %v6, ptr %v5, align 8
  br label %bb3
bb3:
  %v20 = load ptr, ptr %v5, align 8
  %v21 = bitcast ptr %v20 to ptr
  store ptr %v21, ptr %v0
  %v23 = add i32 0, 0
  %v24 = inttoptr i64 0 to ptr
  store ptr %v24, ptr %v22, align 8
  %v26 = add i32 0, 0
  store i32 %v26, ptr %v25, align 4
  %v28 = load ptr, ptr %v22, align 8
  %v30 = bitcast i32 0 to i32
  %v31 = inttoptr i64 0 to ptr
  %v32 = icmp eq ptr %v28, %v31
  br i1 %v32, label %bb5, label %bb4
bb4:
  %v33 = getelementptr inbounds %t22, ptr @__tuzo_sel_advanceBy_, i32 0
  %v34 = load %t22, ptr %v33, align 8
  %v35 = load i32, ptr %v25, align 4
  %v36 = add i32 1, 0
  %v37 = add nsw i32 %v35, %v36
  store i32 %v37, ptr %v25, align 4
  store [2 x i64] zeroinitializer, ptr %ca4.6.a1, align 8
  store %t22 %v34, ptr %ca4.6.a1, align 8
  %ca4.6.a1.v = load [2 x i64], ptr %ca4.6.a1, align 8
  %v38 = call i32 @"CL_Counter$IM_advanceBy$A_1"(ptr %v28, [2 x i64] %ca4.6.a1.v, i32 %v37)
  store i32 %v38, ptr %v29, align 4
  br label %bb6
bb5:
  store i32 %v30, ptr %v29, align 4
  br label %bb6
bb6:
  %v39 = load i32, ptr %v29, align 4
  store i32 %v39, ptr %v27, align 4
  %v41 = load ptr, ptr %v0, align 8
  %v42 = bitcast ptr %v41 to ptr
  %v44 = bitcast i32 0 to i32
  %v45 = inttoptr i64 0 to ptr
  %v46 = icmp eq ptr %v42, %v45
  br i1 %v46, label %bb8, label %bb7
bb7:
  %v47 = getelementptr inbounds %t22, ptr @__tuzo_sel_advanceBy_, i32 0
  %v48 = load %t22, ptr %v47, align 8
  %v49 = load i32, ptr %v25, align 4
  %v50 = add i32 1, 0
  %v51 = add nsw i32 %v49, %v50
  store i32 %v51, ptr %v25, align 4
  store [2 x i64] zeroinitializer, ptr %ca7.6.a1, align 8
  store %t22 %v48, ptr %ca7.6.a1, align 8
  %ca7.6.a1.v = load [2 x i64], ptr %ca7.6.a1, align 8
  %v52 = call i32 @"CL_Counter$IM_advanceBy$A_1"(ptr %v42, [2 x i64] %ca7.6.a1.v, i32 %v51)
  store i32 %v52, ptr %v43, align 4
  br label %bb9
bb8:
  store i32 %v44, ptr %v43, align 4
  br label %bb9
bb9:
  %v53 = load i32, ptr %v43, align 4
  store i32 %v53, ptr %v40, align 4
  %v55 = load ptr, ptr %v0, align 8
  %v56 = bitcast ptr %v55 to ptr
  %v58 = bitcast i32 0 to i32
  %v59 = inttoptr i64 0 to ptr
  %v60 = icmp eq ptr %v56, %v59
  br i1 %v60, label %bb11, label %bb10
bb10:
  %v61 = getelementptr inbounds %t22, ptr @__tuzo_sel_readValue, i32 0
  %v62 = load %t22, ptr %v61, align 8
  %v63 = getelementptr inbounds %t26, ptr %v56, i32 0, i32 0
  %v64 = load ptr, ptr %v63, align 1
  %v65 = getelementptr inbounds %t20, ptr %v64, i32 0, i32 3
  %v66 = load ptr, ptr %v65, align 1
  %v67 = bitcast ptr %v66 to ptr
  %v68 = getelementptr inbounds %t24, ptr %v67, i32 0, i32 329
  %v69 = load ptr, ptr %v68, align 1
  %v70 = bitcast ptr %v69 to ptr
  %v72 = icmp eq ptr %v70, @"CL_Counter$IM_readValue$A_0"
  br i1 %v72, label %bb13, label %bb14
bb11:
  store i32 %v58, ptr %v57, align 4
  br label %bb12
bb12:
  %v75 = load i32, ptr %v57, align 4
  store i32 %v75, ptr %v54, align 4
  %v76 = getelementptr inbounds [42 x i8], ptr @.g9, i64 0, i64 0
  %v77 = load i32, ptr %v27, align 4
  %v78 = load i32, ptr %v40, align 4
  %v79 = load i32, ptr %v54, align 4
  %v80 = load i32, ptr %v25, align 4
  %v81 = call i32 (ptr, ...) @printf(ptr %v76, i32 %v77, i32 %v78, i32 %v79, i32 %v80)
  %v82 = load i32, ptr %v27, align 4
  %v83 = add i32 0, 0
  %v84 = icmp eq i32 %v82, %v83
  %v85 = icmp eq i1 %v84, false
  store i1 %v85, ptr %v86, align 1
  br i1 %v85, label %bb16, label %bb15
bb13:
  store [2 x i64] zeroinitializer, ptr %ca13.0.a1, align 8
  store %t22 %v62, ptr %ca13.0.a1, align 8
  %ca13.0.a1.v = load [2 x i64], ptr %ca13.0.a1, align 8
  %v73 = call i32 @"CL_Counter$IM_readValue$A_0"(ptr %v56, [2 x i64] %ca13.0.a1.v)
  store i32 %v73, ptr %v57, align 4
  br label %bb12
bb14:
  store [2 x i64] zeroinitializer, ptr %ca14.0.a1, align 8
  store %t22 %v62, ptr %ca14.0.a1, align 8
  %ca14.0.a1.v = load [2 x i64], ptr %ca14.0.a1, align 8
  %v74 = call i32 %v70(ptr %v56, [2 x i64] %ca14.0.a1.v)
  store i32 %v74, ptr %v57, align 4
  br label %bb12
bb15:
  %v87 = load i32, ptr %v40, align 4
  %v88 = add i32 1, 0
  %v89 = icmp eq i32 %v87, %v88
  %v90 = icmp eq i1 %v89, false
  store i1 %v90, ptr %v86, align 1
  br label %bb16
bb16:
  %v91 = load i1, ptr %v86, align 1
  store i1 %v91, ptr %v92, align 1
  br i1 %v91, label %bb18, label %bb17
bb17:
  %v93 = load i32, ptr %v54, align 4
  %v94 = add i32 1, 0
  %v95 = icmp eq i32 %v93, %v94
  %v96 = icmp eq i1 %v95, false
  store i1 %v96, ptr %v92, align 1
  br label %bb18
bb18:
  %v97 = load i1, ptr %v92, align 1
  store i1 %v97, ptr %v98, align 1
  br i1 %v97, label %bb20, label %bb19
bb19:
  %v99 = load i32, ptr %v25, align 4
  %v100 = add i32 1, 0
  %v101 = icmp eq i32 %v99, %v100
  %v102 = icmp eq i1 %v101, false
  store i1 %v102, ptr %v98, align 1
  br label %bb20
bb20:
  %v103 = load i1, ptr %v98, align 1
  %v104 = zext i1 %v103 to i32
  %arc.old.20.2 = load ptr, ptr %v0
  call void @tuzo_release(ptr %arc.old.20.2)
  ret i32 %v104
}

declare i32 @tuzo_np_bigint_compare(ptr, ptr)
declare ptr @tuzo_np_bigint_multiply_small(ptr, i32)
declare ptr @"CL_NPObject$CM_alloc$A_0"(ptr, [2 x i64])
declare i32 @printf(ptr, ...)
declare void @"CL_NPObject$IM_dealloc$A_0"(ptr, [2 x i64])
declare ptr @"CL_tuzo_root$IM_description$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_init$A_0"(ptr, [2 x i64])
declare i1 @"CL_tuzo_root$IM_isEqual$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOfClass$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOf$A_1"(ptr, [2 x i64], ptr)
declare void @"CL_NPObject$IM_release$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_retain$A_0"(ptr, [2 x i64])
