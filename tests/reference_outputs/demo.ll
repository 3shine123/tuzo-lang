target triple = "arm64-apple-macosx27.2.0"

%t20 = type { ptr, ptr, i64, ptr, ptr, ptr, i32, ptr, ptr, ptr }
%t22 = type { ptr, i32 }
%t24 = type { i64, i64, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }
%t26 = type { ptr, i32 }
%t32 = type { ptr, i32 }
%t34 = type { ptr, i32 }

@.g0 = private unnamed_addr constant [4 x i8] c"\25\33\63\00"
@.g1 = private unnamed_addr constant [2 x i8] c"\0A\00"

define i32 @main() {
bb0:
  %v0 = alloca [6 x i8]
  %v20 = alloca i32
  %v21 = alloca i32
  %v22 = alloca i32
  %v24 = alloca i32
  %v27 = alloca i32
  %v29 = alloca i32
  %v31 = alloca i32
  %v54 = alloca i1
  %v1 = getelementptr inbounds [6 x i8], ptr %v0, i64 0, i64 0
  %v2 = getelementptr inbounds i8, ptr %v1, i32 0
  %v3 = add i32 65, 0
  %v4 = trunc i32 %v3 to i8
  store i8 %v4, ptr %v2, align 1
  %v5 = getelementptr inbounds i8, ptr %v1, i32 1
  %v6 = add i32 66, 0
  %v7 = trunc i32 %v6 to i8
  store i8 %v7, ptr %v5, align 1
  %v8 = getelementptr inbounds i8, ptr %v1, i32 2
  %v9 = add i32 67, 0
  %v10 = trunc i32 %v9 to i8
  store i8 %v10, ptr %v8, align 1
  %v11 = getelementptr inbounds i8, ptr %v1, i32 3
  %v12 = add i32 68, 0
  %v13 = trunc i32 %v12 to i8
  store i8 %v13, ptr %v11, align 1
  %v14 = getelementptr inbounds i8, ptr %v1, i32 4
  %v15 = add i32 69, 0
  %v16 = trunc i32 %v15 to i8
  store i8 %v16, ptr %v14, align 1
  %v17 = getelementptr inbounds i8, ptr %v1, i32 5
  %v18 = add i32 70, 0
  %v19 = trunc i32 %v18 to i8
  store i8 %v19, ptr %v17, align 1
  %v23 = add i32 0, 0
  store i32 %v23, ptr %v22, align 4
  %v25 = add i32 6, 0
  store i32 %v25, ptr %v24, align 4
  br label %bb1
bb1:
  %v66 = load i32, ptr %v22, align 4
  %v67 = load i32, ptr %v24, align 4
  %v68 = icmp slt i32 %v66, %v67
  br i1 %v68, label %bb2, label %bb4
bb2:
  %v26 = load i32, ptr %v22, align 4
  store i32 %v26, ptr %v20, align 4
  %v28 = add i32 0, 0
  store i32 %v28, ptr %v27, align 4
  %v30 = load i32, ptr %v20, align 4
  store i32 %v30, ptr %v29, align 4
  %v32 = add i32 0, 0
  store i32 %v32, ptr %v31, align 4
  br label %bb5
bb3:
  %v63 = load i32, ptr %v22, align 4
  %v64 = add i32 1, 0
  %v65 = add nsw i32 %v63, %v64
  store i32 %v65, ptr %v22, align 4
  br label %bb1
bb4:
  %v69 = add i32 0, 0
  ret i32 %v69
bb5:
  %v51 = load i32, ptr %v31, align 4
  %v52 = add i32 0, 0
  %v53 = icmp eq i32 %v51, %v52
  store i1 %v53, ptr %v54, align 1
  br i1 %v53, label %bb9, label %bb10
bb6:
  %v33 = load i32, ptr %v27, align 4
  store i32 %v33, ptr %v21, align 4
  %v34 = getelementptr inbounds [4 x i8], ptr @.g0, i64 0, i64 0
  %v35 = getelementptr inbounds [6 x i8], ptr %v0, i64 0, i64 0
  %v36 = load i32, ptr %v20, align 4
  %v37 = bitcast i32 %v36 to i32
  %v38 = getelementptr inbounds i8, ptr %v35, i32 %v37
  %v39 = load i8, ptr %v38, align 1
  %v40 = sext i8 %v39 to i32
  call void (ptr, ...) @__tuzo_NPPrintfBytes(ptr %v34, i32 %v40)
  br label %bb7
bb7:
  %v41 = load i32, ptr %v27, align 4
  %v42 = load i32, ptr %v29, align 4
  %v43 = icmp eq i32 %v41, %v42
  %v44 = zext i1 %v43 to i32
  store i32 %v44, ptr %v31, align 4
  %v45 = load i32, ptr %v27, align 4
  %v46 = load i32, ptr %v31, align 4
  %v47 = add i32 0, 0
  %v48 = icmp eq i32 %v46, %v47
  %v49 = zext i1 %v48 to i32
  %v50 = add nsw i32 %v45, %v49
  store i32 %v50, ptr %v27, align 4
  br label %bb5
bb8:
  %v60 = getelementptr inbounds [2 x i8], ptr @.g1, i64 0, i64 0
  %v61 = call ptr @tuzo_stringFromCstr(ptr %v60)
  %v62 = bitcast ptr %v61 to ptr
  call void (ptr, ...) @NPPrintf(ptr %v62)
  br label %bb3
bb9:
  %v55 = load i32, ptr %v27, align 4
  %v56 = load i32, ptr %v29, align 4
  %v57 = icmp slt i32 %v56, %v55
  %v58 = icmp eq i1 %v57, false
  store i1 %v58, ptr %v54, align 1
  br label %bb10
bb10:
  %v59 = load i1, ptr %v54, align 1
  br i1 %v59, label %bb6, label %bb8
}

declare i32 @tuzo_np_bigint_compare(ptr, ptr)
declare ptr @tuzo_np_bigint_multiply_small(ptr, i32)
declare void @__tuzo_NPPrintfBytes(ptr, ...)
declare void @NPPrintf(ptr, ...)
declare ptr @tuzo_stringFromCstr(ptr)
