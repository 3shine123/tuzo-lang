target triple = "arm64-apple-darwin27.3.0"

%t20 = type { ptr, ptr, i64, ptr, ptr, ptr, i32, ptr, ptr, ptr }
%t22 = type { ptr, i32 }
%t24 = type { i64, i64, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }
%t26 = type { ptr, i32, ptr, i32, i32 }
%t28 = type { ptr, i32 }
%t30 = type { ptr, i32, [20 x ptr], i32, ptr }
%t34 = type { ptr, i32 }
%t60 = type { ptr, i32 }

@.g0 = private unnamed_addr constant [45 x i8] c"\3E\3E\3E\20\E5\BC\80\E5\A7\8B\20\4E\50\46\6F\75\6E\64\61\74\69\6F\6E\20\E5\B7\A5\E5\85\B7\E7\B1\BB\E6\B5\8B\E8\AF\95\20\3C\3C\3C\0A\00"
@"TUZO_CLASS_$_NPDataCollector" = global %t20 { ptr @.g47, ptr @"TUZO_CLASS_$_NPObject", i64 192, ptr @"TUZO_VTABLE_$_NPDataCollector", ptr null, ptr null, i32 0, ptr @"CL_NPDataCollector$IM_dealloc$A_0", ptr null, ptr null }
@.g2 = private unnamed_addr constant [6 x i8] c"\61\6C\6C\6F\63\00"
@__tuzo_sel_alloc = internal global %t22 { ptr @.g2, i32 -1162757354 }
@.g4 = private unnamed_addr constant [19 x i8] c"\69\6E\69\74\57\69\74\68\43\6C\61\73\73\4E\61\6D\65\3A\00"
@__tuzo_sel_initWithClassName_ = internal global %t22 { ptr @.g4, i32 2033166620 }
@.g6 = private unnamed_addr constant [19 x i8] c"\E5\AE\87\E5\AE\99\E8\88\AA\E5\A4\A9\E4\B8\80\E7\8F\AD\00"
@"TUZO_CLASS_$_NPStudent" = global %t20 { ptr @.g44, ptr @"TUZO_CLASS_$_NPObject", i64 32, ptr @"TUZO_VTABLE_$_NPStudent", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@.g8 = private unnamed_addr constant [30 x i8] c"\69\6E\69\74\57\69\74\68\4E\61\6D\65\3A\73\74\75\64\65\6E\74\49\64\3A\73\63\6F\72\65\3A\00"
@__tuzo_sel_initWithName_studentId_score_ = internal global %t22 { ptr @.g8, i32 -1339072142 }
@.g10 = private unnamed_addr constant [7 x i8] c"\E8\89\BE\E4\BC\A6\00"
@.g11 = private unnamed_addr constant [7 x i8] c"\E4\B8\89\E7\AC\A0\00"
@.g12 = private unnamed_addr constant [10 x i8] c"\E9\98\BF\E5\B0\94\E6\95\8F\00"
@.g13 = private unnamed_addr constant [10 x i8] c"\E5\88\A9\E5\A8\81\E5\B0\94\00"
@.g14 = private unnamed_addr constant [12 x i8] c"\61\64\64\53\74\75\64\65\6E\74\3A\00"
@__tuzo_sel_addStudent_ = internal global %t22 { ptr @.g14, i32 -1809756433 }
@.g16 = private unnamed_addr constant [16 x i8] c"\70\72\69\6E\74\41\6C\6C\52\65\63\6F\72\64\73\00"
@__tuzo_sel_printAllRecords = internal global %t22 { ptr @.g16, i32 118181787 }
@.g18 = private unnamed_addr constant [22 x i8] c"\63\61\6C\63\75\6C\61\74\65\41\76\65\72\61\67\65\53\63\6F\72\65\00"
@__tuzo_sel_calculateAverageScore = internal global %t22 { ptr @.g18, i32 1690355496 }
@.g20 = private unnamed_addr constant [39 x i8] c"\0A\5B\E7\BB\9F\E8\AE\A1\E7\BB\93\E6\9E\9C\5D\20\E7\8F\AD\E7\BA\A7\E5\B9\B3\E5\9D\87\E5\88\86\3A\20\25\2E\32\66\0A\00"
@.g21 = private unnamed_addr constant [18 x i8] c"\66\69\6E\64\48\69\67\68\65\73\74\53\63\6F\72\65\72\00"
@__tuzo_sel_findHighestScorer = internal global %t22 { ptr @.g21, i32 981557646 }
@.g23 = private unnamed_addr constant [44 x i8] c"\5B\E8\8D\A3\E8\AA\89\E6\A6\9C\5D\20\E6\9C\80\E9\AB\98\E5\88\86\E8\8E\B7\E5\BE\97\E8\80\85\3A\20\25\73\20\28\25\64\E5\88\86\29\0A\00"
@.g24 = private unnamed_addr constant [8 x i8] c"\67\65\74\4E\61\6D\65\00"
@__tuzo_sel_getName = internal global %t22 { ptr @.g24, i32 521875252 }
@.g26 = private unnamed_addr constant [9 x i8] c"\67\65\74\53\63\6F\72\65\00"
@__tuzo_sel_getScore = internal global %t22 { ptr @.g26, i32 -458914837 }
@.g28 = private unnamed_addr constant [32 x i8] c"\0A\3E\3E\3E\20\E6\AD\A3\E5\9C\A8\E9\87\8A\E6\94\BE\E5\86\85\E5\AD\98\2E\2E\2E\20\3C\3C\3C\0A\00"
@.g29 = private unnamed_addr constant [8 x i8] c"\72\65\6C\65\61\73\65\00"
@__tuzo_sel_release = internal global %t22 { ptr @.g29, i32 272019070 }
@.g31 = private unnamed_addr constant [31 x i8] c"\3E\3E\3E\20\E6\B5\8B\E8\AF\95\E9\A1\BA\E5\88\A9\E7\BB\93\E6\9D\9F\EF\BC\81\20\3C\3C\3C\0A\00"
@.g32 = private unnamed_addr constant [5 x i8] c"\69\6E\69\74\00"
@__tuzo_sel_init = internal global %t22 { ptr @.g32, i32 380752755 }
@.g34 = private unnamed_addr constant [42 x i8] c"\5B\E5\AD\A6\E5\8F\B7\3A\20\25\30\34\64\5D\20\E5\A7\93\E5\90\8D\3A\20\25\2D\38\73\20\7C\20\E5\88\86\E6\95\B0\3A\20\25\64\0A\00"
@.g35 = private unnamed_addr constant [43 x i8] c"\0A\3D\3D\3D\20\E7\8F\AD\E7\BA\A7\3A\20\25\73\20\28\E5\BD\93\E5\89\8D\E6\80\BB\E4\BA\BA\E6\95\B0\3A\20\25\64\29\20\3D\3D\3D\0A\00"
@.g36 = private unnamed_addr constant [12 x i8] c"\64\69\73\70\6C\61\79\49\6E\66\6F\00"
@__tuzo_sel_displayInfo = internal global %t22 { ptr @.g36, i32 -1964239051 }
@.g38 = private unnamed_addr constant [40 x i8] c"\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\0A\00"
@.g39 = private unnamed_addr constant [16 x i8] c"\63\6C\65\61\72\41\6C\6C\52\65\63\6F\72\64\73\00"
@__tuzo_sel_clearAllRecords = internal global %t22 { ptr @.g39, i32 -1649080959 }
@.g41 = private unnamed_addr constant [8 x i8] c"\64\65\61\6C\6C\6F\63\00"
@__tuzo_sel_dealloc = internal global %t22 { ptr @.g41, i32 -644702541 }
@"TUZO_VTABLE_$_NPStudent" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPStudent$IM_initWithName$A_3$A_studentId$A_score", ptr @"CL_NPStudent$IM_getName$A_0", ptr @"CL_NPStudent$IM_getStudentId$A_0", ptr @"CL_NPStudent$IM_getScore$A_0", ptr @"CL_NPStudent$IM_displayInfo$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null }
@.g44 = private unnamed_addr constant [10 x i8] c"\4E\50\53\74\75\64\65\6E\74\00"
@"TUZO_CLASS_$_NPObject" = external global %t20
@"TUZO_VTABLE_$_NPDataCollector" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataCollector$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataCollector$IM_initWithClassName$A_1", ptr @"CL_NPDataCollector$IM_addStudent$A_1", ptr @"CL_NPDataCollector$IM_printAllRecords$A_0", ptr @"CL_NPDataCollector$IM_calculateAverageScore$A_0", ptr @"CL_NPDataCollector$IM_findHighestScorer$A_0", ptr @"CL_NPDataCollector$IM_clearAllRecords$A_0" }
@.g47 = private unnamed_addr constant [16 x i8] c"\4E\50\44\61\74\61\43\6F\6C\6C\65\63\74\6F\72\00"

define weak ptr @"CL_NPStudent$IM_initWithName$A_3$A_studentId$A_score"(ptr %v312, [2 x i64] %a313, ptr %v314, i32 %v315, i32 %v316) {
bb0:
  %v317 = alloca ptr
  %sp313 = alloca [2 x i64], align 8
  store [2 x i64] %a313, ptr %sp313, align 8
  %v313 = load %t22, ptr %sp313, align 8
  %ca0.6.a1 = alloca [2 x i64], align 8
  store ptr %v312, ptr %v317, align 8
  %v318 = load ptr, ptr %v317, align 8
  %v319 = bitcast ptr %v318 to ptr
  %v320 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v321 = load %t22, ptr %v320, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.6.a1, align 8
  store %t22 %v321, ptr %ca0.6.a1, align 8
  %ca0.6.a1.v = load [2 x i64], ptr %ca0.6.a1, align 8
  %v322 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v319, [2 x i64] %ca0.6.a1.v)
  %v323 = bitcast ptr %v322 to ptr
  store ptr %v323, ptr %v317, align 8
  %v324 = load ptr, ptr %v317, align 8
  %v325 = inttoptr i64 0 to ptr
  %v326 = icmp eq ptr %v324, %v325
  %v327 = icmp eq i1 %v326, false
  br i1 %v327, label %bb1, label %bb2
bb1:
  %v328 = load ptr, ptr %v317, align 8
  %v329 = getelementptr inbounds %t26, ptr %v328, i32 0, i32 2
  store ptr %v314, ptr %v329, align 1
  %v330 = load ptr, ptr %v317, align 8
  %v331 = getelementptr inbounds %t26, ptr %v330, i32 0, i32 4
  store i32 %v315, ptr %v331, align 1
  %v332 = load ptr, ptr %v317, align 8
  %v333 = getelementptr inbounds %t26, ptr %v332, i32 0, i32 3
  store i32 %v316, ptr %v333, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v334 = load ptr, ptr %v317, align 8
  %v335 = bitcast ptr %v334 to ptr
  ret ptr %v335
}

define weak ptr @"CL_NPStudent$IM_getName$A_0"(ptr %v336, [2 x i64] %a337) {
bb0:
  %v338 = alloca ptr
  %sp337 = alloca [2 x i64], align 8
  store [2 x i64] %a337, ptr %sp337, align 8
  %v337 = load %t22, ptr %sp337, align 8
  store ptr %v336, ptr %v338, align 8
  %v339 = load ptr, ptr %v338, align 8
  %v340 = getelementptr inbounds %t26, ptr %v339, i32 0, i32 2
  %v341 = load ptr, ptr %v340, align 1
  ret ptr %v341
}

define weak i32 @"CL_NPStudent$IM_getStudentId$A_0"(ptr %v342, [2 x i64] %a343) {
bb0:
  %v344 = alloca ptr
  %sp343 = alloca [2 x i64], align 8
  store [2 x i64] %a343, ptr %sp343, align 8
  %v343 = load %t22, ptr %sp343, align 8
  store ptr %v342, ptr %v344, align 8
  %v345 = load ptr, ptr %v344, align 8
  %v346 = getelementptr inbounds %t26, ptr %v345, i32 0, i32 4
  %v347 = load i32, ptr %v346, align 1
  ret i32 %v347
}

define weak i32 @"CL_NPStudent$IM_getScore$A_0"(ptr %v348, [2 x i64] %a349) {
bb0:
  %v350 = alloca ptr
  %sp349 = alloca [2 x i64], align 8
  store [2 x i64] %a349, ptr %sp349, align 8
  %v349 = load %t22, ptr %sp349, align 8
  store ptr %v348, ptr %v350, align 8
  %v351 = load ptr, ptr %v350, align 8
  %v352 = getelementptr inbounds %t26, ptr %v351, i32 0, i32 3
  %v353 = load i32, ptr %v352, align 1
  ret i32 %v353
}

define weak void @"CL_NPStudent$IM_displayInfo$A_0"(ptr %v354, [2 x i64] %a355) {
bb0:
  %v356 = alloca ptr
  %sp355 = alloca [2 x i64], align 8
  store [2 x i64] %a355, ptr %sp355, align 8
  %v355 = load %t22, ptr %sp355, align 8
  store ptr %v354, ptr %v356, align 8
  %v357 = getelementptr inbounds [42 x i8], ptr @.g34, i64 0, i64 0
  %v358 = load ptr, ptr %v356, align 8
  %v359 = getelementptr inbounds %t26, ptr %v358, i32 0, i32 4
  %v360 = load i32, ptr %v359, align 1
  %v361 = load ptr, ptr %v356, align 8
  %v362 = getelementptr inbounds %t26, ptr %v361, i32 0, i32 2
  %v363 = load ptr, ptr %v362, align 1
  %v364 = load ptr, ptr %v356, align 8
  %v365 = getelementptr inbounds %t26, ptr %v364, i32 0, i32 3
  %v366 = load i32, ptr %v365, align 1
  %v367 = call i32 (ptr, ...) @printf(ptr %v357, i32 %v360, ptr %v363, i32 %v366)
  ret void
}

define weak ptr @"CL_NPDataCollector$IM_initWithClassName$A_1"(ptr %v368, [2 x i64] %a369, ptr %v370) {
bb0:
  %v371 = alloca ptr
  %v387 = alloca i32
  %sp369 = alloca [2 x i64], align 8
  store [2 x i64] %a369, ptr %sp369, align 8
  %v369 = load %t22, ptr %sp369, align 8
  %ca0.7.a1 = alloca [2 x i64], align 8
  store ptr %v368, ptr %v371, align 8
  %v372 = load ptr, ptr %v371, align 8
  %v373 = bitcast ptr %v372 to ptr
  %v374 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v375 = load %t22, ptr %v374, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.7.a1, align 8
  store %t22 %v375, ptr %ca0.7.a1, align 8
  %ca0.7.a1.v = load [2 x i64], ptr %ca0.7.a1, align 8
  %v376 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v373, [2 x i64] %ca0.7.a1.v)
  %v377 = bitcast ptr %v376 to ptr
  store ptr %v377, ptr %v371, align 8
  %v378 = load ptr, ptr %v371, align 8
  %v379 = inttoptr i64 0 to ptr
  %v380 = icmp eq ptr %v378, %v379
  %v381 = icmp eq i1 %v380, false
  br i1 %v381, label %bb1, label %bb2
bb1:
  %v382 = load ptr, ptr %v371, align 8
  %v383 = getelementptr inbounds %t30, ptr %v382, i32 0, i32 4
  store ptr %v370, ptr %v383, align 1
  %v384 = load ptr, ptr %v371, align 8
  %v385 = getelementptr inbounds %t30, ptr %v384, i32 0, i32 3
  %v386 = add i32 0, 0
  store i32 %v386, ptr %v385, align 1
  %v388 = add i32 0, 0
  store i32 %v388, ptr %v387, align 4
  br label %bb3
bb2:
  br label %bb7
bb3:
  %v399 = load i32, ptr %v387, align 4
  %v400 = add i32 20, 0
  %v401 = icmp slt i32 %v399, %v400
  br i1 %v401, label %bb4, label %bb6
bb4:
  %v389 = load ptr, ptr %v371, align 8
  %v390 = getelementptr inbounds %t30, ptr %v389, i32 0, i32 2
  %v391 = getelementptr inbounds [20 x ptr], ptr %v390, i64 0, i64 0
  %v392 = load i32, ptr %v387, align 4
  %v393 = bitcast i32 %v392 to i32
  %v394 = getelementptr inbounds ptr, ptr %v391, i32 %v393
  %v395 = inttoptr i64 0 to ptr
  store ptr %v395, ptr %v394, align 1
  br label %bb5
bb5:
  %v396 = load i32, ptr %v387, align 4
  %v397 = add i32 1, 0
  %v398 = add nsw i32 %v396, %v397
  store i32 %v398, ptr %v387, align 4
  br label %bb3
bb6:
  br label %bb7
bb7:
  %v402 = load ptr, ptr %v371, align 8
  %v403 = bitcast ptr %v402 to ptr
  ret ptr %v403
}

define weak i1 @"CL_NPDataCollector$IM_addStudent$A_1"(ptr %v404, [2 x i64] %a405, ptr %v406) {
bb0:
  %v407 = alloca ptr
  %v414 = alloca i1
  %sp405 = alloca [2 x i64], align 8
  store [2 x i64] %a405, ptr %sp405, align 8
  %v405 = load %t22, ptr %sp405, align 8
  store ptr %v404, ptr %v407, align 8
  %v408 = load ptr, ptr %v407, align 8
  %v409 = getelementptr inbounds %t30, ptr %v408, i32 0, i32 3
  %v410 = load i32, ptr %v409, align 1
  %v411 = add i32 20, 0
  %v412 = icmp slt i32 %v410, %v411
  %v413 = icmp eq i1 %v412, false
  store i1 %v413, ptr %v414, align 1
  br i1 %v413, label %bb2, label %bb1
bb1:
  %v415 = inttoptr i64 0 to ptr
  %v416 = icmp eq ptr %v406, %v415
  store i1 %v416, ptr %v414, align 1
  br label %bb2
bb2:
  %v417 = load i1, ptr %v414, align 1
  br i1 %v417, label %bb3, label %bb4
bb3:
  %v418 = add i32 0, 0
  %v419 = icmp ne i32 %v418, 0
  ret i1 %v419
bb4:
  br label %bb5
bb5:
  %v420 = load ptr, ptr %v407, align 8
  %v421 = getelementptr inbounds %t30, ptr %v420, i32 0, i32 2
  %v422 = getelementptr inbounds [20 x ptr], ptr %v421, i64 0, i64 0
  %v423 = load ptr, ptr %v407, align 8
  %v424 = getelementptr inbounds %t30, ptr %v423, i32 0, i32 3
  %v425 = load i32, ptr %v424, align 1
  %v426 = bitcast i32 %v425 to i32
  %v427 = getelementptr inbounds ptr, ptr %v422, i32 %v426
  store ptr %v406, ptr %v427, align 1
  %v428 = load ptr, ptr %v407, align 8
  %v429 = getelementptr inbounds %t30, ptr %v428, i32 0, i32 3
  %v430 = load i32, ptr %v429, align 1
  %v431 = add i32 1, 0
  %v432 = add nsw i32 %v430, %v431
  store i32 %v432, ptr %v429, align 1
  %v433 = add i32 1, 0
  %v434 = icmp ne i32 %v433, 0
  ret i1 %v434
}

define weak void @"CL_NPDataCollector$IM_printAllRecords$A_0"(ptr %v435, [2 x i64] %a436) {
bb0:
  %v437 = alloca ptr
  %v446 = alloca i32
  %sp436 = alloca [2 x i64], align 8
  store [2 x i64] %a436, ptr %sp436, align 8
  %v436 = load %t22, ptr %sp436, align 8
  %ca7.10.a1 = alloca [2 x i64], align 8
  store ptr %v435, ptr %v437, align 8
  %v438 = getelementptr inbounds [43 x i8], ptr @.g35, i64 0, i64 0
  %v439 = load ptr, ptr %v437, align 8
  %v440 = getelementptr inbounds %t30, ptr %v439, i32 0, i32 4
  %v441 = load ptr, ptr %v440, align 1
  %v442 = load ptr, ptr %v437, align 8
  %v443 = getelementptr inbounds %t30, ptr %v442, i32 0, i32 3
  %v444 = load i32, ptr %v443, align 1
  %v445 = call i32 (ptr, ...) @printf(ptr %v438, ptr %v441, i32 %v444)
  %v447 = add i32 0, 0
  store i32 %v447, ptr %v446, align 4
  br label %bb1
bb1:
  %v480 = load i32, ptr %v446, align 4
  %v481 = load ptr, ptr %v437, align 8
  %v482 = getelementptr inbounds %t30, ptr %v481, i32 0, i32 3
  %v483 = load i32, ptr %v482, align 1
  %v484 = icmp slt i32 %v480, %v483
  br i1 %v484, label %bb2, label %bb4
bb2:
  %v448 = load ptr, ptr %v437, align 8
  %v449 = getelementptr inbounds %t30, ptr %v448, i32 0, i32 2
  %v450 = getelementptr inbounds [20 x ptr], ptr %v449, i64 0, i64 0
  %v451 = load i32, ptr %v446, align 4
  %v452 = bitcast i32 %v451 to i32
  %v453 = getelementptr inbounds ptr, ptr %v450, i32 %v452
  %v454 = load ptr, ptr %v453, align 1
  %v455 = inttoptr i64 0 to ptr
  %v456 = icmp eq ptr %v454, %v455
  %v457 = icmp eq i1 %v456, false
  br i1 %v457, label %bb5, label %bb6
bb3:
  %v477 = load i32, ptr %v446, align 4
  %v478 = add i32 1, 0
  %v479 = add nsw i32 %v477, %v478
  store i32 %v479, ptr %v446, align 4
  br label %bb1
bb4:
  %v485 = getelementptr inbounds [40 x i8], ptr @.g38, i64 0, i64 0
  %v486 = call i32 (ptr, ...) @printf(ptr %v485)
  ret void
bb5:
  %v458 = load ptr, ptr %v437, align 8
  %v459 = getelementptr inbounds %t30, ptr %v458, i32 0, i32 2
  %v460 = getelementptr inbounds [20 x ptr], ptr %v459, i64 0, i64 0
  %v461 = load i32, ptr %v446, align 4
  %v462 = bitcast i32 %v461 to i32
  %v463 = getelementptr inbounds ptr, ptr %v460, i32 %v462
  %v464 = load ptr, ptr %v463, align 1
  %v465 = inttoptr i64 0 to ptr
  %v466 = icmp eq ptr %v464, %v465
  br i1 %v466, label %bb8, label %bb7
bb6:
  br label %bb10
bb7:
  %v467 = getelementptr inbounds %t22, ptr @__tuzo_sel_displayInfo, i32 0
  %v468 = load %t22, ptr %v467, align 8
  %v469 = getelementptr inbounds %t26, ptr %v464, i32 0, i32 0
  %v470 = load ptr, ptr %v469, align 1
  %v471 = getelementptr inbounds %t20, ptr %v470, i32 0, i32 3
  %v472 = load ptr, ptr %v471, align 1
  %v473 = bitcast ptr %v472 to ptr
  %v474 = getelementptr inbounds %t24, ptr %v473, i32 0, i32 333
  %v475 = load ptr, ptr %v474, align 1
  %v476 = bitcast ptr %v475 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.10.a1, align 8
  store %t22 %v468, ptr %ca7.10.a1, align 8
  %ca7.10.a1.v = load [2 x i64], ptr %ca7.10.a1, align 8
  call void %v476(ptr %v464, [2 x i64] %ca7.10.a1.v)
  br label %bb9
bb8:
  br label %bb9
bb9:
  br label %bb10
bb10:
  br label %bb3
}

define weak double @"CL_NPDataCollector$IM_calculateAverageScore$A_0"(ptr %v487, [2 x i64] %a488) {
bb0:
  %v489 = alloca ptr
  %v496 = alloca i32
  %v498 = alloca i32
  %v508 = alloca i32
  %sp488 = alloca [2 x i64], align 8
  store [2 x i64] %a488, ptr %sp488, align 8
  %v488 = load %t22, ptr %sp488, align 8
  %ca8.10.a1 = alloca [2 x i64], align 8
  store ptr %v487, ptr %v489, align 8
  %v490 = load ptr, ptr %v489, align 8
  %v491 = getelementptr inbounds %t30, ptr %v490, i32 0, i32 3
  %v492 = load i32, ptr %v491, align 1
  %v493 = add i32 0, 0
  %v494 = icmp eq i32 %v492, %v493
  br i1 %v494, label %bb1, label %bb2
bb1:
  %v495 = fadd double 0.0, 0.0
  ret double %v495
bb2:
  br label %bb3
bb3:
  %v497 = add i32 0, 0
  store i32 %v497, ptr %v496, align 4
  %v499 = add i32 0, 0
  store i32 %v499, ptr %v498, align 4
  br label %bb4
bb4:
  %v528 = load i32, ptr %v498, align 4
  %v529 = load ptr, ptr %v489, align 8
  %v530 = getelementptr inbounds %t30, ptr %v529, i32 0, i32 3
  %v531 = load i32, ptr %v530, align 1
  %v532 = icmp slt i32 %v528, %v531
  br i1 %v532, label %bb5, label %bb7
bb5:
  %v500 = load i32, ptr %v496, align 4
  %v501 = load ptr, ptr %v489, align 8
  %v502 = getelementptr inbounds %t30, ptr %v501, i32 0, i32 2
  %v503 = getelementptr inbounds [20 x ptr], ptr %v502, i64 0, i64 0
  %v504 = load i32, ptr %v498, align 4
  %v505 = bitcast i32 %v504 to i32
  %v506 = getelementptr inbounds ptr, ptr %v503, i32 %v505
  %v507 = load ptr, ptr %v506, align 1
  %v509 = bitcast i32 0 to i32
  %v510 = inttoptr i64 0 to ptr
  %v511 = icmp eq ptr %v507, %v510
  br i1 %v511, label %bb9, label %bb8
bb6:
  %v525 = load i32, ptr %v498, align 4
  %v526 = add i32 1, 0
  %v527 = add nsw i32 %v525, %v526
  store i32 %v527, ptr %v498, align 4
  br label %bb4
bb7:
  %v533 = load i32, ptr %v496, align 4
  %v534 = sitofp i32 %v533 to double
  %v535 = load ptr, ptr %v489, align 8
  %v536 = getelementptr inbounds %t30, ptr %v535, i32 0, i32 3
  %v537 = load i32, ptr %v536, align 1
  %v538 = sitofp i32 %v537 to double
  %v539 = fdiv double %v534, %v538
  ret double %v539
bb8:
  %v512 = getelementptr inbounds %t22, ptr @__tuzo_sel_getScore, i32 0
  %v513 = load %t22, ptr %v512, align 8
  %v514 = getelementptr inbounds %t26, ptr %v507, i32 0, i32 0
  %v515 = load ptr, ptr %v514, align 1
  %v516 = getelementptr inbounds %t20, ptr %v515, i32 0, i32 3
  %v517 = load ptr, ptr %v516, align 1
  %v518 = bitcast ptr %v517 to ptr
  %v519 = getelementptr inbounds %t24, ptr %v518, i32 0, i32 332
  %v520 = load ptr, ptr %v519, align 1
  %v521 = bitcast ptr %v520 to ptr
  store [2 x i64] zeroinitializer, ptr %ca8.10.a1, align 8
  store %t22 %v513, ptr %ca8.10.a1, align 8
  %ca8.10.a1.v = load [2 x i64], ptr %ca8.10.a1, align 8
  %v522 = call i32 %v521(ptr %v507, [2 x i64] %ca8.10.a1.v)
  store i32 %v522, ptr %v508, align 4
  br label %bb10
bb9:
  store i32 %v509, ptr %v508, align 4
  br label %bb10
bb10:
  %v523 = load i32, ptr %v508, align 4
  %v524 = add nsw i32 %v500, %v523
  store i32 %v524, ptr %v496, align 4
  br label %bb6
}

define weak ptr @"CL_NPDataCollector$IM_findHighestScorer$A_0"(ptr %v540, [2 x i64] %a541) {
bb0:
  %v542 = alloca ptr
  %v549 = alloca ptr
  %v557 = alloca i32
  %v566 = alloca i32
  %v583 = alloca i32
  %sp541 = alloca [2 x i64], align 8
  store [2 x i64] %a541, ptr %sp541, align 8
  %v541 = load %t22, ptr %sp541, align 8
  %ca8.10.a1 = alloca [2 x i64], align 8
  %ca11.10.a1 = alloca [2 x i64], align 8
  store ptr %v540, ptr %v542, align 8
  %v543 = load ptr, ptr %v542, align 8
  %v544 = getelementptr inbounds %t30, ptr %v543, i32 0, i32 3
  %v545 = load i32, ptr %v544, align 1
  %v546 = add i32 0, 0
  %v547 = icmp eq i32 %v545, %v546
  br i1 %v547, label %bb1, label %bb2
bb1:
  %v548 = inttoptr i64 0 to ptr
  ret ptr %v548
bb2:
  br label %bb3
bb3:
  %v550 = load ptr, ptr %v542, align 8
  %v551 = getelementptr inbounds %t30, ptr %v550, i32 0, i32 2
  %v552 = getelementptr inbounds [20 x ptr], ptr %v551, i64 0, i64 0
  %v553 = add i32 0, 0
  %v554 = bitcast i32 %v553 to i32
  %v555 = getelementptr inbounds ptr, ptr %v552, i32 %v554
  %v556 = load ptr, ptr %v555, align 1
  store ptr %v556, ptr %v549, align 8
  %v558 = add i32 1, 0
  store i32 %v558, ptr %v557, align 4
  br label %bb4
bb4:
  %v610 = load i32, ptr %v557, align 4
  %v611 = load ptr, ptr %v542, align 8
  %v612 = getelementptr inbounds %t30, ptr %v611, i32 0, i32 3
  %v613 = load i32, ptr %v612, align 1
  %v614 = icmp slt i32 %v610, %v613
  br i1 %v614, label %bb5, label %bb7
bb5:
  %v559 = load ptr, ptr %v542, align 8
  %v560 = getelementptr inbounds %t30, ptr %v559, i32 0, i32 2
  %v561 = getelementptr inbounds [20 x ptr], ptr %v560, i64 0, i64 0
  %v562 = load i32, ptr %v557, align 4
  %v563 = bitcast i32 %v562 to i32
  %v564 = getelementptr inbounds ptr, ptr %v561, i32 %v563
  %v565 = load ptr, ptr %v564, align 1
  %v567 = bitcast i32 0 to i32
  %v568 = inttoptr i64 0 to ptr
  %v569 = icmp eq ptr %v565, %v568
  br i1 %v569, label %bb9, label %bb8
bb6:
  %v607 = load i32, ptr %v557, align 4
  %v608 = add i32 1, 0
  %v609 = add nsw i32 %v607, %v608
  store i32 %v609, ptr %v557, align 4
  br label %bb4
bb7:
  %v615 = load ptr, ptr %v549, align 8
  ret ptr %v615
bb8:
  %v570 = getelementptr inbounds %t22, ptr @__tuzo_sel_getScore, i32 0
  %v571 = load %t22, ptr %v570, align 8
  %v572 = getelementptr inbounds %t26, ptr %v565, i32 0, i32 0
  %v573 = load ptr, ptr %v572, align 1
  %v574 = getelementptr inbounds %t20, ptr %v573, i32 0, i32 3
  %v575 = load ptr, ptr %v574, align 1
  %v576 = bitcast ptr %v575 to ptr
  %v577 = getelementptr inbounds %t24, ptr %v576, i32 0, i32 332
  %v578 = load ptr, ptr %v577, align 1
  %v579 = bitcast ptr %v578 to ptr
  store [2 x i64] zeroinitializer, ptr %ca8.10.a1, align 8
  store %t22 %v571, ptr %ca8.10.a1, align 8
  %ca8.10.a1.v = load [2 x i64], ptr %ca8.10.a1, align 8
  %v580 = call i32 %v579(ptr %v565, [2 x i64] %ca8.10.a1.v)
  store i32 %v580, ptr %v566, align 4
  br label %bb10
bb9:
  store i32 %v567, ptr %v566, align 4
  br label %bb10
bb10:
  %v581 = load i32, ptr %v566, align 4
  %v582 = load ptr, ptr %v549, align 8
  %v584 = bitcast i32 0 to i32
  %v585 = inttoptr i64 0 to ptr
  %v586 = icmp eq ptr %v582, %v585
  br i1 %v586, label %bb12, label %bb11
bb11:
  %v587 = getelementptr inbounds %t22, ptr @__tuzo_sel_getScore, i32 0
  %v588 = load %t22, ptr %v587, align 8
  %v589 = getelementptr inbounds %t26, ptr %v582, i32 0, i32 0
  %v590 = load ptr, ptr %v589, align 1
  %v591 = getelementptr inbounds %t20, ptr %v590, i32 0, i32 3
  %v592 = load ptr, ptr %v591, align 1
  %v593 = bitcast ptr %v592 to ptr
  %v594 = getelementptr inbounds %t24, ptr %v593, i32 0, i32 332
  %v595 = load ptr, ptr %v594, align 1
  %v596 = bitcast ptr %v595 to ptr
  store [2 x i64] zeroinitializer, ptr %ca11.10.a1, align 8
  store %t22 %v588, ptr %ca11.10.a1, align 8
  %ca11.10.a1.v = load [2 x i64], ptr %ca11.10.a1, align 8
  %v597 = call i32 %v596(ptr %v582, [2 x i64] %ca11.10.a1.v)
  store i32 %v597, ptr %v583, align 4
  br label %bb13
bb12:
  store i32 %v584, ptr %v583, align 4
  br label %bb13
bb13:
  %v598 = load i32, ptr %v583, align 4
  %v599 = icmp slt i32 %v598, %v581
  br i1 %v599, label %bb14, label %bb15
bb14:
  %v600 = load ptr, ptr %v542, align 8
  %v601 = getelementptr inbounds %t30, ptr %v600, i32 0, i32 2
  %v602 = getelementptr inbounds [20 x ptr], ptr %v601, i64 0, i64 0
  %v603 = load i32, ptr %v557, align 4
  %v604 = bitcast i32 %v603 to i32
  %v605 = getelementptr inbounds ptr, ptr %v602, i32 %v604
  %v606 = load ptr, ptr %v605, align 1
  store ptr %v606, ptr %v549, align 8
  br label %bb16
bb15:
  br label %bb16
bb16:
  br label %bb6
}

define weak void @"CL_NPDataCollector$IM_clearAllRecords$A_0"(ptr %v616, [2 x i64] %a617) {
bb0:
  %v618 = alloca ptr
  %v619 = alloca i32
  %sp617 = alloca [2 x i64], align 8
  store [2 x i64] %a617, ptr %sp617, align 8
  %v617 = load %t22, ptr %sp617, align 8
  %ca7.10.a1 = alloca [2 x i64], align 8
  store ptr %v616, ptr %v618, align 8
  %v620 = add i32 0, 0
  store i32 %v620, ptr %v619, align 4
  br label %bb1
bb1:
  %v661 = load i32, ptr %v619, align 4
  %v662 = load ptr, ptr %v618, align 8
  %v663 = getelementptr inbounds %t30, ptr %v662, i32 0, i32 3
  %v664 = load i32, ptr %v663, align 1
  %v665 = icmp slt i32 %v661, %v664
  br i1 %v665, label %bb2, label %bb4
bb2:
  %v621 = load ptr, ptr %v618, align 8
  %v622 = getelementptr inbounds %t30, ptr %v621, i32 0, i32 2
  %v623 = getelementptr inbounds [20 x ptr], ptr %v622, i64 0, i64 0
  %v624 = load i32, ptr %v619, align 4
  %v625 = bitcast i32 %v624 to i32
  %v626 = getelementptr inbounds ptr, ptr %v623, i32 %v625
  %v627 = load ptr, ptr %v626, align 1
  %v628 = inttoptr i64 0 to ptr
  %v629 = icmp eq ptr %v627, %v628
  %v630 = icmp eq i1 %v629, false
  br i1 %v630, label %bb5, label %bb6
bb3:
  %v658 = load i32, ptr %v619, align 4
  %v659 = add i32 1, 0
  %v660 = add nsw i32 %v658, %v659
  store i32 %v660, ptr %v619, align 4
  br label %bb1
bb4:
  %v666 = load ptr, ptr %v618, align 8
  %v667 = getelementptr inbounds %t30, ptr %v666, i32 0, i32 3
  %v668 = add i32 0, 0
  store i32 %v668, ptr %v667, align 1
  ret void
bb5:
  %v631 = load ptr, ptr %v618, align 8
  %v632 = getelementptr inbounds %t30, ptr %v631, i32 0, i32 2
  %v633 = getelementptr inbounds [20 x ptr], ptr %v632, i64 0, i64 0
  %v634 = load i32, ptr %v619, align 4
  %v635 = bitcast i32 %v634 to i32
  %v636 = getelementptr inbounds ptr, ptr %v633, i32 %v635
  %v637 = load ptr, ptr %v636, align 1
  %v638 = bitcast ptr %v637 to ptr
  %v639 = inttoptr i64 0 to ptr
  %v640 = icmp eq ptr %v638, %v639
  br i1 %v640, label %bb8, label %bb7
bb6:
  br label %bb10
bb7:
  %v641 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v642 = load %t22, ptr %v641, align 8
  %v643 = getelementptr inbounds %t28, ptr %v638, i32 0, i32 0
  %v644 = load ptr, ptr %v643, align 1
  %v645 = getelementptr inbounds %t20, ptr %v644, i32 0, i32 3
  %v646 = load ptr, ptr %v645, align 1
  %v647 = bitcast ptr %v646 to ptr
  %v648 = getelementptr inbounds %t24, ptr %v647, i32 0, i32 231
  %v649 = load ptr, ptr %v648, align 1
  %v650 = bitcast ptr %v649 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.10.a1, align 8
  store %t22 %v642, ptr %ca7.10.a1, align 8
  %ca7.10.a1.v = load [2 x i64], ptr %ca7.10.a1, align 8
  call void %v650(ptr %v638, [2 x i64] %ca7.10.a1.v)
  br label %bb9
bb8:
  br label %bb9
bb9:
  %v651 = load ptr, ptr %v618, align 8
  %v652 = getelementptr inbounds %t30, ptr %v651, i32 0, i32 2
  %v653 = getelementptr inbounds [20 x ptr], ptr %v652, i64 0, i64 0
  %v654 = load i32, ptr %v619, align 4
  %v655 = bitcast i32 %v654 to i32
  %v656 = getelementptr inbounds ptr, ptr %v653, i32 %v655
  %v657 = inttoptr i64 0 to ptr
  store ptr %v657, ptr %v656, align 1
  br label %bb10
bb10:
  br label %bb3
}

define weak void @"CL_NPDataCollector$IM_dealloc$A_0"(ptr %v669, [2 x i64] %a670) {
bb0:
  %v671 = alloca ptr
  %sp670 = alloca [2 x i64], align 8
  store [2 x i64] %a670, ptr %sp670, align 8
  %v670 = load %t22, ptr %sp670, align 8
  %ca1.10.a1 = alloca [2 x i64], align 8
  %ca3.4.a1 = alloca [2 x i64], align 8
  store ptr %v669, ptr %v671, align 8
  %v672 = load ptr, ptr %v671, align 8
  %v673 = inttoptr i64 0 to ptr
  %v674 = icmp eq ptr %v672, %v673
  br i1 %v674, label %bb2, label %bb1
bb1:
  %v675 = getelementptr inbounds %t22, ptr @__tuzo_sel_clearAllRecords, i32 0
  %v676 = load %t22, ptr %v675, align 8
  %v677 = getelementptr inbounds %t30, ptr %v672, i32 0, i32 0
  %v678 = load ptr, ptr %v677, align 1
  %v679 = getelementptr inbounds %t20, ptr %v678, i32 0, i32 3
  %v680 = load ptr, ptr %v679, align 1
  %v681 = bitcast ptr %v680 to ptr
  %v682 = getelementptr inbounds %t24, ptr %v681, i32 0, i32 339
  %v683 = load ptr, ptr %v682, align 1
  %v684 = bitcast ptr %v683 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.10.a1, align 8
  store %t22 %v676, ptr %ca1.10.a1, align 8
  %ca1.10.a1.v = load [2 x i64], ptr %ca1.10.a1, align 8
  call void %v684(ptr %v672, [2 x i64] %ca1.10.a1.v)
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v685 = load ptr, ptr %v671, align 8
  %v686 = bitcast ptr %v685 to ptr
  %v687 = getelementptr inbounds %t22, ptr @__tuzo_sel_dealloc, i32 0
  %v688 = load %t22, ptr %v687, align 8
  store [2 x i64] zeroinitializer, ptr %ca3.4.a1, align 8
  store %t22 %v688, ptr %ca3.4.a1, align 8
  %ca3.4.a1.v = load [2 x i64], ptr %ca3.4.a1, align 8
  call void @"CL_NPObject$IM_dealloc$A_0"(ptr %v686, [2 x i64] %ca3.4.a1.v)
  ret void
}

define i32 @main(i32 %v0, ptr %v1) {
bb0:
  %v5 = alloca ptr
  %v11 = alloca ptr
  %v29 = alloca ptr
  %v35 = alloca ptr
  %v55 = alloca ptr
  %v61 = alloca ptr
  %v81 = alloca ptr
  %v87 = alloca ptr
  %v107 = alloca ptr
  %v113 = alloca ptr
  %v134 = alloca i1
  %v151 = alloca i1
  %v168 = alloca i1
  %v185 = alloca i1
  %v214 = alloca double
  %v216 = alloca double
  %v235 = alloca ptr
  %v237 = alloca ptr
  %v259 = alloca ptr
  %v276 = alloca i32
  %ca0.26.a1 = alloca [2 x i64], align 8
  %ca1.11.a1 = alloca [2 x i64], align 8
  %ca3.6.a1 = alloca [2 x i64], align 8
  %ca4.13.a1 = alloca [2 x i64], align 8
  %ca6.6.a1 = alloca [2 x i64], align 8
  %ca7.13.a1 = alloca [2 x i64], align 8
  %ca9.6.a1 = alloca [2 x i64], align 8
  %ca10.13.a1 = alloca [2 x i64], align 8
  %ca12.6.a1 = alloca [2 x i64], align 8
  %ca13.13.a1 = alloca [2 x i64], align 8
  %ca16.11.a1 = alloca [2 x i64], align 8
  %ca19.11.a1 = alloca [2 x i64], align 8
  %ca22.11.a1 = alloca [2 x i64], align 8
  %ca25.11.a1 = alloca [2 x i64], align 8
  %ca28.10.a1 = alloca [2 x i64], align 8
  %ca31.10.a1 = alloca [2 x i64], align 8
  %ca34.10.a1 = alloca [2 x i64], align 8
  %ca39.10.a1 = alloca [2 x i64], align 8
  %ca42.10.a1 = alloca [2 x i64], align 8
  %ca46.10.a1 = alloca [2 x i64], align 8
  %v2 = call ptr @tuzo_autoreleasepool_push()
  %v3 = getelementptr inbounds [45 x i8], ptr @.g0, i64 0, i64 0
  %v4 = call i32 (ptr, ...) @printf(ptr %v3)
  %v6 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPDataCollector", i32 0
  %v7 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v8 = load %t22, ptr %v7, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.26.a1, align 8
  store %t22 %v8, ptr %ca0.26.a1, align 8
  %ca0.26.a1.v = load [2 x i64], ptr %ca0.26.a1, align 8
  %v9 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v6, [2 x i64] %ca0.26.a1.v)
  %v10 = bitcast ptr %v9 to ptr
  %v12 = inttoptr i64 0 to ptr
  %v13 = inttoptr i64 0 to ptr
  %v14 = icmp eq ptr %v10, %v13
  br i1 %v14, label %bb2, label %bb1
bb1:
  %v15 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithClassName_, i32 0
  %v16 = load %t22, ptr %v15, align 8
  %v17 = getelementptr inbounds [19 x i8], ptr @.g6, i64 0, i64 0
  %v18 = getelementptr inbounds %t30, ptr %v10, i32 0, i32 0
  %v19 = load ptr, ptr %v18, align 1
  %v20 = getelementptr inbounds %t20, ptr %v19, i32 0, i32 3
  %v21 = load ptr, ptr %v20, align 1
  %v22 = bitcast ptr %v21 to ptr
  %v23 = getelementptr inbounds %t24, ptr %v22, i32 0, i32 334
  %v24 = load ptr, ptr %v23, align 1
  %v25 = bitcast ptr %v24 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.11.a1, align 8
  store %t22 %v16, ptr %ca1.11.a1, align 8
  %ca1.11.a1.v = load [2 x i64], ptr %ca1.11.a1, align 8
  %v26 = call ptr %v25(ptr %v10, [2 x i64] %ca1.11.a1.v, ptr %v17)
  store ptr %v26, ptr %v11, align 8
  br label %bb3
bb2:
  store ptr %v12, ptr %v11, align 8
  br label %bb3
bb3:
  %v27 = load ptr, ptr %v11, align 8
  %v28 = bitcast ptr %v27 to ptr
  store ptr %v28, ptr %v5, align 8
  %v30 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPStudent", i32 0
  %v31 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v32 = load %t22, ptr %v31, align 8
  store [2 x i64] zeroinitializer, ptr %ca3.6.a1, align 8
  store %t22 %v32, ptr %ca3.6.a1, align 8
  %ca3.6.a1.v = load [2 x i64], ptr %ca3.6.a1, align 8
  %v33 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v30, [2 x i64] %ca3.6.a1.v)
  %v34 = bitcast ptr %v33 to ptr
  %v36 = inttoptr i64 0 to ptr
  %v37 = inttoptr i64 0 to ptr
  %v38 = icmp eq ptr %v34, %v37
  br i1 %v38, label %bb5, label %bb4
bb4:
  %v39 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithName_studentId_score_, i32 0
  %v40 = load %t22, ptr %v39, align 8
  %v41 = getelementptr inbounds [7 x i8], ptr @.g10, i64 0, i64 0
  %v42 = add i32 1001, 0
  %v43 = add i32 95, 0
  %v44 = getelementptr inbounds %t26, ptr %v34, i32 0, i32 0
  %v45 = load ptr, ptr %v44, align 1
  %v46 = getelementptr inbounds %t20, ptr %v45, i32 0, i32 3
  %v47 = load ptr, ptr %v46, align 1
  %v48 = bitcast ptr %v47 to ptr
  %v49 = getelementptr inbounds %t24, ptr %v48, i32 0, i32 329
  %v50 = load ptr, ptr %v49, align 1
  %v51 = bitcast ptr %v50 to ptr
  store [2 x i64] zeroinitializer, ptr %ca4.13.a1, align 8
  store %t22 %v40, ptr %ca4.13.a1, align 8
  %ca4.13.a1.v = load [2 x i64], ptr %ca4.13.a1, align 8
  %v52 = call ptr %v51(ptr %v34, [2 x i64] %ca4.13.a1.v, ptr %v41, i32 %v42, i32 %v43)
  store ptr %v52, ptr %v35, align 8
  br label %bb6
bb5:
  store ptr %v36, ptr %v35, align 8
  br label %bb6
bb6:
  %v53 = load ptr, ptr %v35, align 8
  %v54 = bitcast ptr %v53 to ptr
  store ptr %v54, ptr %v29, align 8
  %v56 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPStudent", i32 0
  %v57 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v58 = load %t22, ptr %v57, align 8
  store [2 x i64] zeroinitializer, ptr %ca6.6.a1, align 8
  store %t22 %v58, ptr %ca6.6.a1, align 8
  %ca6.6.a1.v = load [2 x i64], ptr %ca6.6.a1, align 8
  %v59 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v56, [2 x i64] %ca6.6.a1.v)
  %v60 = bitcast ptr %v59 to ptr
  %v62 = inttoptr i64 0 to ptr
  %v63 = inttoptr i64 0 to ptr
  %v64 = icmp eq ptr %v60, %v63
  br i1 %v64, label %bb8, label %bb7
bb7:
  %v65 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithName_studentId_score_, i32 0
  %v66 = load %t22, ptr %v65, align 8
  %v67 = getelementptr inbounds [7 x i8], ptr @.g11, i64 0, i64 0
  %v68 = add i32 1002, 0
  %v69 = add i32 98, 0
  %v70 = getelementptr inbounds %t26, ptr %v60, i32 0, i32 0
  %v71 = load ptr, ptr %v70, align 1
  %v72 = getelementptr inbounds %t20, ptr %v71, i32 0, i32 3
  %v73 = load ptr, ptr %v72, align 1
  %v74 = bitcast ptr %v73 to ptr
  %v75 = getelementptr inbounds %t24, ptr %v74, i32 0, i32 329
  %v76 = load ptr, ptr %v75, align 1
  %v77 = bitcast ptr %v76 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.13.a1, align 8
  store %t22 %v66, ptr %ca7.13.a1, align 8
  %ca7.13.a1.v = load [2 x i64], ptr %ca7.13.a1, align 8
  %v78 = call ptr %v77(ptr %v60, [2 x i64] %ca7.13.a1.v, ptr %v67, i32 %v68, i32 %v69)
  store ptr %v78, ptr %v61, align 8
  br label %bb9
bb8:
  store ptr %v62, ptr %v61, align 8
  br label %bb9
bb9:
  %v79 = load ptr, ptr %v61, align 8
  %v80 = bitcast ptr %v79 to ptr
  store ptr %v80, ptr %v55, align 8
  %v82 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPStudent", i32 0
  %v83 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v84 = load %t22, ptr %v83, align 8
  store [2 x i64] zeroinitializer, ptr %ca9.6.a1, align 8
  store %t22 %v84, ptr %ca9.6.a1, align 8
  %ca9.6.a1.v = load [2 x i64], ptr %ca9.6.a1, align 8
  %v85 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v82, [2 x i64] %ca9.6.a1.v)
  %v86 = bitcast ptr %v85 to ptr
  %v88 = inttoptr i64 0 to ptr
  %v89 = inttoptr i64 0 to ptr
  %v90 = icmp eq ptr %v86, %v89
  br i1 %v90, label %bb11, label %bb10
bb10:
  %v91 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithName_studentId_score_, i32 0
  %v92 = load %t22, ptr %v91, align 8
  %v93 = getelementptr inbounds [10 x i8], ptr @.g12, i64 0, i64 0
  %v94 = add i32 1003, 0
  %v95 = add i32 92, 0
  %v96 = getelementptr inbounds %t26, ptr %v86, i32 0, i32 0
  %v97 = load ptr, ptr %v96, align 1
  %v98 = getelementptr inbounds %t20, ptr %v97, i32 0, i32 3
  %v99 = load ptr, ptr %v98, align 1
  %v100 = bitcast ptr %v99 to ptr
  %v101 = getelementptr inbounds %t24, ptr %v100, i32 0, i32 329
  %v102 = load ptr, ptr %v101, align 1
  %v103 = bitcast ptr %v102 to ptr
  store [2 x i64] zeroinitializer, ptr %ca10.13.a1, align 8
  store %t22 %v92, ptr %ca10.13.a1, align 8
  %ca10.13.a1.v = load [2 x i64], ptr %ca10.13.a1, align 8
  %v104 = call ptr %v103(ptr %v86, [2 x i64] %ca10.13.a1.v, ptr %v93, i32 %v94, i32 %v95)
  store ptr %v104, ptr %v87, align 8
  br label %bb12
bb11:
  store ptr %v88, ptr %v87, align 8
  br label %bb12
bb12:
  %v105 = load ptr, ptr %v87, align 8
  %v106 = bitcast ptr %v105 to ptr
  store ptr %v106, ptr %v81, align 8
  %v108 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPStudent", i32 0
  %v109 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v110 = load %t22, ptr %v109, align 8
  store [2 x i64] zeroinitializer, ptr %ca12.6.a1, align 8
  store %t22 %v110, ptr %ca12.6.a1, align 8
  %ca12.6.a1.v = load [2 x i64], ptr %ca12.6.a1, align 8
  %v111 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v108, [2 x i64] %ca12.6.a1.v)
  %v112 = bitcast ptr %v111 to ptr
  %v114 = inttoptr i64 0 to ptr
  %v115 = inttoptr i64 0 to ptr
  %v116 = icmp eq ptr %v112, %v115
  br i1 %v116, label %bb14, label %bb13
bb13:
  %v117 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithName_studentId_score_, i32 0
  %v118 = load %t22, ptr %v117, align 8
  %v119 = getelementptr inbounds [10 x i8], ptr @.g13, i64 0, i64 0
  %v120 = add i32 1004, 0
  %v121 = add i32 100, 0
  %v122 = getelementptr inbounds %t26, ptr %v112, i32 0, i32 0
  %v123 = load ptr, ptr %v122, align 1
  %v124 = getelementptr inbounds %t20, ptr %v123, i32 0, i32 3
  %v125 = load ptr, ptr %v124, align 1
  %v126 = bitcast ptr %v125 to ptr
  %v127 = getelementptr inbounds %t24, ptr %v126, i32 0, i32 329
  %v128 = load ptr, ptr %v127, align 1
  %v129 = bitcast ptr %v128 to ptr
  store [2 x i64] zeroinitializer, ptr %ca13.13.a1, align 8
  store %t22 %v118, ptr %ca13.13.a1, align 8
  %ca13.13.a1.v = load [2 x i64], ptr %ca13.13.a1, align 8
  %v130 = call ptr %v129(ptr %v112, [2 x i64] %ca13.13.a1.v, ptr %v119, i32 %v120, i32 %v121)
  store ptr %v130, ptr %v113, align 8
  br label %bb15
bb14:
  store ptr %v114, ptr %v113, align 8
  br label %bb15
bb15:
  %v131 = load ptr, ptr %v113, align 8
  %v132 = bitcast ptr %v131 to ptr
  store ptr %v132, ptr %v107, align 8
  %v133 = load ptr, ptr %v5, align 8
  %v135 = inttoptr i64 0 to ptr
  %v136 = icmp eq ptr %v133, %v135
  br i1 %v136, label %bb17, label %bb16
bb16:
  %v137 = getelementptr inbounds %t22, ptr @__tuzo_sel_addStudent_, i32 0
  %v138 = load %t22, ptr %v137, align 8
  %v139 = load ptr, ptr %v29, align 8
  %v140 = getelementptr inbounds %t30, ptr %v133, i32 0, i32 0
  %v141 = load ptr, ptr %v140, align 1
  %v142 = getelementptr inbounds %t20, ptr %v141, i32 0, i32 3
  %v143 = load ptr, ptr %v142, align 1
  %v144 = bitcast ptr %v143 to ptr
  %v145 = getelementptr inbounds %t24, ptr %v144, i32 0, i32 335
  %v146 = load ptr, ptr %v145, align 1
  %v147 = bitcast ptr %v146 to ptr
  store [2 x i64] zeroinitializer, ptr %ca16.11.a1, align 8
  store %t22 %v138, ptr %ca16.11.a1, align 8
  %ca16.11.a1.v = load [2 x i64], ptr %ca16.11.a1, align 8
  %v148 = call i1 %v147(ptr %v133, [2 x i64] %ca16.11.a1.v, ptr %v139)
  store i1 %v148, ptr %v134, align 1
  br label %bb18
bb17:
  store i1 false, ptr %v134, align 1
  br label %bb18
bb18:
  %v149 = load i1, ptr %v134, align 1
  %v150 = load ptr, ptr %v5, align 8
  %v152 = inttoptr i64 0 to ptr
  %v153 = icmp eq ptr %v150, %v152
  br i1 %v153, label %bb20, label %bb19
bb19:
  %v154 = getelementptr inbounds %t22, ptr @__tuzo_sel_addStudent_, i32 0
  %v155 = load %t22, ptr %v154, align 8
  %v156 = load ptr, ptr %v55, align 8
  %v157 = getelementptr inbounds %t30, ptr %v150, i32 0, i32 0
  %v158 = load ptr, ptr %v157, align 1
  %v159 = getelementptr inbounds %t20, ptr %v158, i32 0, i32 3
  %v160 = load ptr, ptr %v159, align 1
  %v161 = bitcast ptr %v160 to ptr
  %v162 = getelementptr inbounds %t24, ptr %v161, i32 0, i32 335
  %v163 = load ptr, ptr %v162, align 1
  %v164 = bitcast ptr %v163 to ptr
  store [2 x i64] zeroinitializer, ptr %ca19.11.a1, align 8
  store %t22 %v155, ptr %ca19.11.a1, align 8
  %ca19.11.a1.v = load [2 x i64], ptr %ca19.11.a1, align 8
  %v165 = call i1 %v164(ptr %v150, [2 x i64] %ca19.11.a1.v, ptr %v156)
  store i1 %v165, ptr %v151, align 1
  br label %bb21
bb20:
  store i1 false, ptr %v151, align 1
  br label %bb21
bb21:
  %v166 = load i1, ptr %v151, align 1
  %v167 = load ptr, ptr %v5, align 8
  %v169 = inttoptr i64 0 to ptr
  %v170 = icmp eq ptr %v167, %v169
  br i1 %v170, label %bb23, label %bb22
bb22:
  %v171 = getelementptr inbounds %t22, ptr @__tuzo_sel_addStudent_, i32 0
  %v172 = load %t22, ptr %v171, align 8
  %v173 = load ptr, ptr %v81, align 8
  %v174 = getelementptr inbounds %t30, ptr %v167, i32 0, i32 0
  %v175 = load ptr, ptr %v174, align 1
  %v176 = getelementptr inbounds %t20, ptr %v175, i32 0, i32 3
  %v177 = load ptr, ptr %v176, align 1
  %v178 = bitcast ptr %v177 to ptr
  %v179 = getelementptr inbounds %t24, ptr %v178, i32 0, i32 335
  %v180 = load ptr, ptr %v179, align 1
  %v181 = bitcast ptr %v180 to ptr
  store [2 x i64] zeroinitializer, ptr %ca22.11.a1, align 8
  store %t22 %v172, ptr %ca22.11.a1, align 8
  %ca22.11.a1.v = load [2 x i64], ptr %ca22.11.a1, align 8
  %v182 = call i1 %v181(ptr %v167, [2 x i64] %ca22.11.a1.v, ptr %v173)
  store i1 %v182, ptr %v168, align 1
  br label %bb24
bb23:
  store i1 false, ptr %v168, align 1
  br label %bb24
bb24:
  %v183 = load i1, ptr %v168, align 1
  %v184 = load ptr, ptr %v5, align 8
  %v186 = inttoptr i64 0 to ptr
  %v187 = icmp eq ptr %v184, %v186
  br i1 %v187, label %bb26, label %bb25
bb25:
  %v188 = getelementptr inbounds %t22, ptr @__tuzo_sel_addStudent_, i32 0
  %v189 = load %t22, ptr %v188, align 8
  %v190 = load ptr, ptr %v107, align 8
  %v191 = getelementptr inbounds %t30, ptr %v184, i32 0, i32 0
  %v192 = load ptr, ptr %v191, align 1
  %v193 = getelementptr inbounds %t20, ptr %v192, i32 0, i32 3
  %v194 = load ptr, ptr %v193, align 1
  %v195 = bitcast ptr %v194 to ptr
  %v196 = getelementptr inbounds %t24, ptr %v195, i32 0, i32 335
  %v197 = load ptr, ptr %v196, align 1
  %v198 = bitcast ptr %v197 to ptr
  store [2 x i64] zeroinitializer, ptr %ca25.11.a1, align 8
  store %t22 %v189, ptr %ca25.11.a1, align 8
  %ca25.11.a1.v = load [2 x i64], ptr %ca25.11.a1, align 8
  %v199 = call i1 %v198(ptr %v184, [2 x i64] %ca25.11.a1.v, ptr %v190)
  store i1 %v199, ptr %v185, align 1
  br label %bb27
bb26:
  store i1 false, ptr %v185, align 1
  br label %bb27
bb27:
  %v200 = load i1, ptr %v185, align 1
  %v201 = load ptr, ptr %v5, align 8
  %v202 = inttoptr i64 0 to ptr
  %v203 = icmp eq ptr %v201, %v202
  br i1 %v203, label %bb29, label %bb28
bb28:
  %v204 = getelementptr inbounds %t22, ptr @__tuzo_sel_printAllRecords, i32 0
  %v205 = load %t22, ptr %v204, align 8
  %v206 = getelementptr inbounds %t30, ptr %v201, i32 0, i32 0
  %v207 = load ptr, ptr %v206, align 1
  %v208 = getelementptr inbounds %t20, ptr %v207, i32 0, i32 3
  %v209 = load ptr, ptr %v208, align 1
  %v210 = bitcast ptr %v209 to ptr
  %v211 = getelementptr inbounds %t24, ptr %v210, i32 0, i32 336
  %v212 = load ptr, ptr %v211, align 1
  %v213 = bitcast ptr %v212 to ptr
  store [2 x i64] zeroinitializer, ptr %ca28.10.a1, align 8
  store %t22 %v205, ptr %ca28.10.a1, align 8
  %ca28.10.a1.v = load [2 x i64], ptr %ca28.10.a1, align 8
  call void %v213(ptr %v201, [2 x i64] %ca28.10.a1.v)
  br label %bb30
bb29:
  br label %bb30
bb30:
  %v215 = load ptr, ptr %v5, align 8
  %v217 = sitofp i32 0 to double
  %v218 = inttoptr i64 0 to ptr
  %v219 = icmp eq ptr %v215, %v218
  br i1 %v219, label %bb32, label %bb31
bb31:
  %v220 = getelementptr inbounds %t22, ptr @__tuzo_sel_calculateAverageScore, i32 0
  %v221 = load %t22, ptr %v220, align 8
  %v222 = getelementptr inbounds %t30, ptr %v215, i32 0, i32 0
  %v223 = load ptr, ptr %v222, align 1
  %v224 = getelementptr inbounds %t20, ptr %v223, i32 0, i32 3
  %v225 = load ptr, ptr %v224, align 1
  %v226 = bitcast ptr %v225 to ptr
  %v227 = getelementptr inbounds %t24, ptr %v226, i32 0, i32 337
  %v228 = load ptr, ptr %v227, align 1
  %v229 = bitcast ptr %v228 to ptr
  store [2 x i64] zeroinitializer, ptr %ca31.10.a1, align 8
  store %t22 %v221, ptr %ca31.10.a1, align 8
  %ca31.10.a1.v = load [2 x i64], ptr %ca31.10.a1, align 8
  %v230 = call double %v229(ptr %v215, [2 x i64] %ca31.10.a1.v)
  store double %v230, ptr %v216, align 8
  br label %bb33
bb32:
  store double %v217, ptr %v216, align 8
  br label %bb33
bb33:
  %v231 = load double, ptr %v216, align 8
  store double %v231, ptr %v214, align 8
  %v232 = getelementptr inbounds [39 x i8], ptr @.g20, i64 0, i64 0
  %v233 = load double, ptr %v214, align 8
  %v234 = call i32 (ptr, ...) @printf(ptr %v232, double %v233)
  %v236 = load ptr, ptr %v5, align 8
  %v238 = inttoptr i64 0 to ptr
  %v239 = inttoptr i64 0 to ptr
  %v240 = icmp eq ptr %v236, %v239
  br i1 %v240, label %bb35, label %bb34
bb34:
  %v241 = getelementptr inbounds %t22, ptr @__tuzo_sel_findHighestScorer, i32 0
  %v242 = load %t22, ptr %v241, align 8
  %v243 = getelementptr inbounds %t30, ptr %v236, i32 0, i32 0
  %v244 = load ptr, ptr %v243, align 1
  %v245 = getelementptr inbounds %t20, ptr %v244, i32 0, i32 3
  %v246 = load ptr, ptr %v245, align 1
  %v247 = bitcast ptr %v246 to ptr
  %v248 = getelementptr inbounds %t24, ptr %v247, i32 0, i32 338
  %v249 = load ptr, ptr %v248, align 1
  %v250 = bitcast ptr %v249 to ptr
  store [2 x i64] zeroinitializer, ptr %ca34.10.a1, align 8
  store %t22 %v242, ptr %ca34.10.a1, align 8
  %ca34.10.a1.v = load [2 x i64], ptr %ca34.10.a1, align 8
  %v251 = call ptr %v250(ptr %v236, [2 x i64] %ca34.10.a1.v)
  store ptr %v251, ptr %v237, align 8
  br label %bb36
bb35:
  store ptr %v238, ptr %v237, align 8
  br label %bb36
bb36:
  %v252 = load ptr, ptr %v237, align 8
  store ptr %v252, ptr %v235, align 8
  %v253 = load ptr, ptr %v235, align 8
  %v254 = inttoptr i64 0 to ptr
  %v255 = icmp eq ptr %v253, %v254
  %v256 = icmp eq i1 %v255, false
  br i1 %v256, label %bb37, label %bb38
bb37:
  %v257 = getelementptr inbounds [44 x i8], ptr @.g23, i64 0, i64 0
  %v258 = load ptr, ptr %v235, align 8
  %v260 = inttoptr i64 0 to ptr
  %v261 = inttoptr i64 0 to ptr
  %v262 = icmp eq ptr %v258, %v261
  br i1 %v262, label %bb40, label %bb39
bb38:
  br label %bb45
bb39:
  %v263 = getelementptr inbounds %t22, ptr @__tuzo_sel_getName, i32 0
  %v264 = load %t22, ptr %v263, align 8
  %v265 = getelementptr inbounds %t26, ptr %v258, i32 0, i32 0
  %v266 = load ptr, ptr %v265, align 1
  %v267 = getelementptr inbounds %t20, ptr %v266, i32 0, i32 3
  %v268 = load ptr, ptr %v267, align 1
  %v269 = bitcast ptr %v268 to ptr
  %v270 = getelementptr inbounds %t24, ptr %v269, i32 0, i32 330
  %v271 = load ptr, ptr %v270, align 1
  %v272 = bitcast ptr %v271 to ptr
  store [2 x i64] zeroinitializer, ptr %ca39.10.a1, align 8
  store %t22 %v264, ptr %ca39.10.a1, align 8
  %ca39.10.a1.v = load [2 x i64], ptr %ca39.10.a1, align 8
  %v273 = call ptr %v272(ptr %v258, [2 x i64] %ca39.10.a1.v)
  store ptr %v273, ptr %v259, align 8
  br label %bb41
bb40:
  store ptr %v260, ptr %v259, align 8
  br label %bb41
bb41:
  %v274 = load ptr, ptr %v259, align 8
  %v275 = load ptr, ptr %v235, align 8
  %v277 = bitcast i32 0 to i32
  %v278 = inttoptr i64 0 to ptr
  %v279 = icmp eq ptr %v275, %v278
  br i1 %v279, label %bb43, label %bb42
bb42:
  %v280 = getelementptr inbounds %t22, ptr @__tuzo_sel_getScore, i32 0
  %v281 = load %t22, ptr %v280, align 8
  %v282 = getelementptr inbounds %t26, ptr %v275, i32 0, i32 0
  %v283 = load ptr, ptr %v282, align 1
  %v284 = getelementptr inbounds %t20, ptr %v283, i32 0, i32 3
  %v285 = load ptr, ptr %v284, align 1
  %v286 = bitcast ptr %v285 to ptr
  %v287 = getelementptr inbounds %t24, ptr %v286, i32 0, i32 332
  %v288 = load ptr, ptr %v287, align 1
  %v289 = bitcast ptr %v288 to ptr
  store [2 x i64] zeroinitializer, ptr %ca42.10.a1, align 8
  store %t22 %v281, ptr %ca42.10.a1, align 8
  %ca42.10.a1.v = load [2 x i64], ptr %ca42.10.a1, align 8
  %v290 = call i32 %v289(ptr %v275, [2 x i64] %ca42.10.a1.v)
  store i32 %v290, ptr %v276, align 4
  br label %bb44
bb43:
  store i32 %v277, ptr %v276, align 4
  br label %bb44
bb44:
  %v291 = load i32, ptr %v276, align 4
  %v292 = call i32 (ptr, ...) @printf(ptr %v257, ptr %v274, i32 %v291)
  br label %bb45
bb45:
  %v293 = getelementptr inbounds [32 x i8], ptr @.g28, i64 0, i64 0
  %v294 = call i32 (ptr, ...) @printf(ptr %v293)
  %v295 = load ptr, ptr %v5, align 8
  %v296 = bitcast ptr %v295 to ptr
  %v297 = inttoptr i64 0 to ptr
  %v298 = icmp eq ptr %v296, %v297
  br i1 %v298, label %bb47, label %bb46
bb46:
  %v299 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v300 = load %t22, ptr %v299, align 8
  %v301 = getelementptr inbounds %t28, ptr %v296, i32 0, i32 0
  %v302 = load ptr, ptr %v301, align 1
  %v303 = getelementptr inbounds %t20, ptr %v302, i32 0, i32 3
  %v304 = load ptr, ptr %v303, align 1
  %v305 = bitcast ptr %v304 to ptr
  %v306 = getelementptr inbounds %t24, ptr %v305, i32 0, i32 231
  %v307 = load ptr, ptr %v306, align 1
  %v308 = bitcast ptr %v307 to ptr
  store [2 x i64] zeroinitializer, ptr %ca46.10.a1, align 8
  store %t22 %v300, ptr %ca46.10.a1, align 8
  %ca46.10.a1.v = load [2 x i64], ptr %ca46.10.a1, align 8
  call void %v308(ptr %v296, [2 x i64] %ca46.10.a1.v)
  br label %bb48
bb47:
  br label %bb48
bb48:
  %v309 = getelementptr inbounds [31 x i8], ptr @.g31, i64 0, i64 0
  %v310 = call i32 (ptr, ...) @printf(ptr %v309)
  call void @tuzo_autoreleasepool_pop(ptr %v2)
  %v311 = add i32 0, 0
  ret i32 %v311
}

declare i32 @tuzo_np_bigint_compare(ptr, ptr)
declare ptr @tuzo_np_bigint_multiply_small(ptr, i32)
declare ptr @tuzo_autoreleasepool_push()
declare void @tuzo_autoreleasepool_pop(ptr)
declare i32 @printf(ptr, ...)
declare ptr @"CL_NPObject$CM_alloc$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_init$A_0"(ptr, [2 x i64])
declare void @"CL_NPObject$IM_dealloc$A_0"(ptr, [2 x i64])
declare ptr @"CL_tuzo_root$IM_description$A_0"(ptr, [2 x i64])
declare i1 @"CL_tuzo_root$IM_isEqual$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOfClass$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOf$A_1"(ptr, [2 x i64], ptr)
declare void @"CL_NPObject$IM_release$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_retain$A_0"(ptr, [2 x i64])
