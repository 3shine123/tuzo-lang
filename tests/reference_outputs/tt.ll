target triple = "arm64-apple-macosx27.2.0"

%t20 = type { ptr, ptr, i64, ptr, ptr, ptr, i32, ptr, ptr, ptr }
%t22 = type { ptr, i32 }
%t24 = type { i64, i64, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }
%t26 = type { ptr, i32, ptr, ptr, ptr }
%t27 = type { ptr, i32 }
%t30 = type { ptr, i32, ptr, i32, i32, ptr }
%t32 = type { ptr, i32, ptr }
%t35 = type { ptr, i32 }
%t65 = type { ptr, i32 }

@.g0 = private unnamed_addr constant [61 x i8] c"\3E\3E\3E\20\E5\BC\80\E5\A7\8B\20\4E\50\46\6F\75\6E\64\61\74\69\6F\6E\20\E5\85\B3\E9\94\AE\E5\AD\97\E5\AF\86\E9\9B\86\E5\9E\8B\E5\8E\8B\E5\8A\9B\E6\B5\8B\E8\AF\95\20\3C\3C\3C\0A\0A\00"
@"TUZO_CLASS_$_NPCollectionInspector" = global %t20 { ptr @.g60, ptr @"TUZO_CLASS_$_NPObject", i64 24, ptr @"TUZO_VTABLE_$_NPCollectionInspector", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@.g2 = private unnamed_addr constant [6 x i8] c"\61\6C\6C\6F\63\00"
@__tuzo_sel_alloc = internal global %t22 { ptr @.g2, i32 -1162757354 }
@.g4 = private unnamed_addr constant [14 x i8] c"\69\6E\69\74\57\69\74\68\4E\61\6D\65\3A\00"
@__tuzo_sel_initWithName_ = internal global %t22 { ptr @.g4, i32 -469274834 }
@.g6 = private unnamed_addr constant [16 x i8] c"\E6\A0\B8\E5\BF\83\E5\AE\A1\E8\AE\A1\E5\99\A8\00"
@"TUZO_CLASS_$_NPDataContainer" = global %t20 { ptr @.g58, ptr @"TUZO_CLASS_$_NPObject", i64 40, ptr @"TUZO_VTABLE_$_NPDataContainer", ptr null, ptr null, i32 0, ptr @"CL_NPDataContainer$IM_dealloc$A_0", ptr null, ptr null }
@.g8 = private unnamed_addr constant [18 x i8] c"\69\6E\69\74\57\69\74\68\43\61\70\61\63\69\74\79\3A\00"
@__tuzo_sel_initWithCapacity_ = internal global %t22 { ptr @.g8, i32 871639599 }
@.g10 = private unnamed_addr constant [13 x i8] c"\73\65\74\44\65\6C\65\67\61\74\65\3A\00"
@__tuzo_sel_setDelegate_ = internal global %t22 { ptr @.g10, i32 1996329690 }
@"TUZO_CLASS_$_NPObject" = external global %t20
@.g13 = private unnamed_addr constant [5 x i8] c"\69\6E\69\74\00"
@__tuzo_sel_init = internal global %t22 { ptr @.g13, i32 380752755 }
@.g15 = private unnamed_addr constant [30 x i8] c"\2D\2D\2D\20\E5\B0\9D\E8\AF\95\E6\8F\92\E5\85\A5\E5\85\83\E7\B4\A0\20\31\20\2D\2D\2D\0A\00"
@.g16 = private unnamed_addr constant [18 x i8] c"\73\65\74\4F\62\6A\65\63\74\3A\66\6F\72\4B\65\79\3A\00"
@__tuzo_sel_setObject_forKey_ = internal global %t22 { ptr @.g16, i32 1601833482 }
@.g18 = private unnamed_addr constant [12 x i8] c"\45\6E\67\69\6E\65\54\6F\6B\65\6E\00"
@.g19 = private unnamed_addr constant [31 x i8] c"\0A\2D\2D\2D\20\E5\B0\9D\E8\AF\95\E6\8F\92\E5\85\A5\E5\85\83\E7\B4\A0\20\32\20\2D\2D\2D\0A\00"
@.g20 = private unnamed_addr constant [12 x i8] c"\57\65\61\70\6F\6E\54\6F\6B\65\6E\00"
@.g21 = private unnamed_addr constant [58 x i8] c"\0A\2D\2D\2D\20\E5\B0\9D\E8\AF\95\E6\8F\92\E5\85\A5\E5\85\83\E7\B4\A0\20\33\20\28\E9\A2\84\E6\9C\9F\E8\A7\A6\E5\8F\91\E5\AE\B9\E9\87\8F\E6\8A\A5\E8\AD\A6\29\20\2D\2D\2D\0A\00"
@.g22 = private unnamed_addr constant [12 x i8] c"\53\68\69\65\6C\64\54\6F\6B\65\6E\00"
@.g23 = private unnamed_addr constant [65 x i8] c"\5B\E4\B8\BB\E7\A8\8B\E5\BA\8F\5D\20\E5\85\83\E7\B4\A0\20\33\20\E6\8F\92\E5\85\A5\E5\A4\B1\E8\B4\A5\EF\BC\8C\E9\98\BB\E6\96\AD\E6\9C\BA\E5\88\B6\E6\AD\A3\E5\B8\B8\E5\B7\A5\E4\BD\9C\E3\80\82\0A\00"
@.g24 = private unnamed_addr constant [41 x i8] c"\0A\2D\2D\2D\20\E8\BF\90\E8\A1\8C\E6\97\B6\E9\80\89\E6\8B\A9\E5\99\A8\E8\A7\A3\E6\9E\90\E6\B5\8B\E8\AF\95\20\2D\2D\2D\0A\00"
@.g25 = private unnamed_addr constant [21 x i8] c"\70\65\72\66\6F\72\6D\53\65\6C\65\63\74\6F\72\54\65\73\74\3A\00"
@__tuzo_sel_performSelectorTest_ = internal global %t22 { ptr @.g25, i32 -54038933 }
@.g27 = private unnamed_addr constant [28 x i8] c"\63\6F\6C\6C\65\63\74\69\6F\6E\44\69\64\52\65\61\63\68\43\61\70\61\63\69\74\79\3A\00"
@.g28 = private unnamed_addr constant [47 x i8] c"\0A\3E\3E\3E\20\E6\AD\A3\E5\9C\A8\E6\8C\89\E5\BC\95\E7\94\A8\E8\AE\A1\E6\95\B0\E9\87\8A\E6\94\BE\E5\AF\B9\E8\B1\A1\2E\2E\2E\20\3C\3C\3C\0A\00"
@.g29 = private unnamed_addr constant [8 x i8] c"\72\65\6C\65\61\73\65\00"
@__tuzo_sel_release = internal global %t22 { ptr @.g29, i32 272019070 }
@.g31 = private unnamed_addr constant [55 x i8] c"\3E\3E\3E\20\E6\89\80\E6\9C\89\20\40\20\E5\85\B3\E9\94\AE\E5\AD\97\E8\AF\AD\E6\B3\95\E6\B5\8B\E8\AF\95\E9\A1\BA\E5\88\A9\E7\BB\93\E6\9D\9F\EF\BC\81\20\3C\3C\3C\0A\00"
@.g32 = private unnamed_addr constant [8 x i8] c"\64\65\61\6C\6C\6F\63\00"
@__tuzo_sel_dealloc = internal global %t22 { ptr @.g32, i32 -644702541 }
@__tuzo_sel_collectionDidReachCapacity_ = internal global %t22 { ptr @.g27, i32 409135549 }
@"TUZO_CLASS_$_NPDataNode" = global %t20 { ptr @.g56, ptr @"TUZO_CLASS_$_NPObject", i64 40, ptr @"TUZO_VTABLE_$_NPDataNode", ptr null, ptr null, i32 0, ptr @"CL_NPDataNode$IM_dealloc$A_0", ptr null, ptr null }
@.g36 = private unnamed_addr constant [19 x i8] c"\69\6E\69\74\57\69\74\68\4B\65\79\3A\76\61\6C\75\65\3A\00"
@__tuzo_sel_initWithKey_value_ = internal global %t22 { ptr @.g36, i32 -2094403303 }
@.g38 = private unnamed_addr constant [13 x i8] c"\73\65\74\4E\65\78\74\4E\6F\64\65\3A\00"
@__tuzo_sel_setNextNode_ = internal global %t22 { ptr @.g38, i32 -1126841628 }
@.g40 = private unnamed_addr constant [23 x i8] c"\63\6F\6C\6C\65\63\74\69\6F\6E\3A\64\69\64\41\64\64\49\74\65\6D\3A\00"
@__tuzo_sel_collection_didAddItem_ = internal global %t22 { ptr @.g40, i32 -1505494376 }
@.g42 = private unnamed_addr constant [4 x i8] c"\6B\65\79\00"
@__tuzo_sel_key = internal global %t22 { ptr @.g42, i32 1746258028 }
@.g44 = private unnamed_addr constant [6 x i8] c"\76\61\6C\75\65\00"
@__tuzo_sel_value = internal global %t22 { ptr @.g44, i32 1113510858 }
@.g46 = private unnamed_addr constant [9 x i8] c"\6E\65\78\74\4E\6F\64\65\00"
@__tuzo_sel_nextNode = internal global %t22 { ptr @.g46, i32 -1334158092 }
@.g48 = private unnamed_addr constant [62 x i8] c"\5B\E5\AE\B9\E5\99\A8\E6\97\A5\E5\BF\97\5D\20\E6\AD\A3\E5\9C\A8\E5\B0\9D\E8\AF\95\E8\A7\A3\E6\9E\90\E5\8A\A8\E6\80\81\E6\8C\87\E4\BB\A4\3A\20\40\73\65\6C\65\63\74\6F\72\28\25\73\29\0A\00"
@.g49 = private unnamed_addr constant [72 x i8] c"\5B\25\73\20\E6\8A\A5\E5\91\8A\5D\20\E8\AD\A6\E5\91\8A\EF\BC\9A\E5\AE\B9\E5\99\A8\E5\B7\B2\E6\BB\A1\EF\BC\81\E5\BD\93\E5\89\8D\E6\95\B0\E9\87\8F\3A\20\25\64\2C\20\E6\9C\80\E5\A4\A7\E5\AE\B9\E9\87\8F\3A\20\25\64\0A\00"
@.g50 = private unnamed_addr constant [6 x i8] c"\63\6F\75\6E\74\00"
@__tuzo_sel_count = internal global %t22 { ptr @.g50, i32 967958004 }
@.g52 = private unnamed_addr constant [12 x i8] c"\6D\61\78\43\61\70\61\63\69\74\79\00"
@__tuzo_sel_maxCapacity = internal global %t22 { ptr @.g52, i32 1875375221 }
@.g54 = private unnamed_addr constant [60 x i8] c"\5B\25\73\20\E6\8A\A5\E5\91\8A\5D\20\E6\88\90\E5\8A\9F\E6\8D\95\E8\8E\B7\E5\85\A5\E5\BA\93\E4\BA\8B\E4\BB\B6\EF\BC\8C\E6\96\B0\E5\85\83\E7\B4\A0\E5\9C\B0\E5\9D\80\3A\20\25\70\0A\00"
@"TUZO_VTABLE_$_NPDataNode" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataNode$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataNode$IM_key$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataNode$IM_initWithKey$A_2$A_value", ptr null, ptr null, ptr @"CL_NPDataNode$IM_nextNode$A_0", ptr null, ptr null, ptr @"CL_NPDataNode$IM_setKey$A_1", ptr null, ptr @"CL_NPDataNode$IM_setNextNode$A_1", ptr @"CL_NPDataNode$IM_setValue$A_1", ptr @"CL_NPDataNode$IM_value$A_0" }
@.g56 = private unnamed_addr constant [11 x i8] c"\4E\50\44\61\74\61\4E\6F\64\65\00"
@"TUZO_VTABLE_$_NPDataContainer" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataContainer$IM_count$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataContainer$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataContainer$IM_initWithCapacity$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataContainer$IM_objectForKey$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataContainer$IM_setObject$A_2$A_forKey", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPDataContainer$IM_delegate$A_0", ptr null, ptr null, ptr @"CL_NPDataContainer$IM_maxCapacity$A_0", ptr null, ptr @"CL_NPDataContainer$IM_performSelectorTest$A_1", ptr @"CL_NPDataContainer$IM_setDelegate$A_1", ptr null, ptr @"CL_NPDataContainer$IM_setMaxCapacity$A_1", ptr null, ptr null, ptr null }
@.g58 = private unnamed_addr constant [16 x i8] c"\4E\50\44\61\74\61\43\6F\6E\74\61\69\6E\65\72\00"
@"TUZO_VTABLE_$_NPCollectionInspector" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1", ptr @"CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem", ptr null, ptr null, ptr @"CL_NPCollectionInspector$IM_initWithName$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null }
@.g60 = private unnamed_addr constant [22 x i8] c"\4E\50\43\6F\6C\6C\65\63\74\69\6F\6E\49\6E\73\70\65\63\74\6F\72\00"

define weak ptr @"CL_NPDataNode$IM_initWithKey$A_2$A_value"(ptr %v284, [2 x i64] %a285, ptr %v286, ptr %v287) {
bb0:
  %v288 = alloca ptr
  %sp285 = alloca [2 x i64], align 8
  store [2 x i64] %a285, ptr %sp285, align 8
  %v285 = load %t22, ptr %sp285, align 8
  %ca0.6.a1 = alloca [2 x i64], align 8
  store ptr %v284, ptr %v288, align 8
  %v289 = load ptr, ptr %v288, align 8
  %v290 = bitcast ptr %v289 to ptr
  %v291 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v292 = load %t22, ptr %v291, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.6.a1, align 8
  store %t22 %v292, ptr %ca0.6.a1, align 8
  %ca0.6.a1.v = load [2 x i64], ptr %ca0.6.a1, align 8
  %v293 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v290, [2 x i64] %ca0.6.a1.v)
  %v294 = bitcast ptr %v293 to ptr
  store ptr %v294, ptr %v288, align 8
  %v295 = load ptr, ptr %v288, align 8
  %v296 = inttoptr i64 0 to ptr
  %v297 = icmp eq ptr %v295, %v296
  %v298 = icmp eq i1 %v297, false
  br i1 %v298, label %bb1, label %bb2
bb1:
  %v299 = load ptr, ptr %v288, align 8
  %v300 = getelementptr inbounds %t26, ptr %v299, i32 0, i32 2
  store ptr %v286, ptr %v300, align 1
  %v301 = load ptr, ptr %v288, align 8
  %v302 = getelementptr inbounds %t26, ptr %v301, i32 0, i32 3
  store ptr %v287, ptr %v302, align 1
  %v303 = load ptr, ptr %v288, align 8
  %v304 = getelementptr inbounds %t26, ptr %v303, i32 0, i32 4
  %v305 = inttoptr i64 0 to ptr
  store ptr %v305, ptr %v304, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v306 = load ptr, ptr %v288, align 8
  %v307 = bitcast ptr %v306 to ptr
  ret ptr %v307
}

define weak void @"CL_NPDataNode$IM_dealloc$A_0"(ptr %v308, [2 x i64] %a309) {
bb0:
  %v310 = alloca ptr
  %sp309 = alloca [2 x i64], align 8
  store [2 x i64] %a309, ptr %sp309, align 8
  %v309 = load %t22, ptr %sp309, align 8
  %ca3.10.a1 = alloca [2 x i64], align 8
  %ca6.4.a1 = alloca [2 x i64], align 8
  store ptr %v308, ptr %v310, align 8
  %v311 = load ptr, ptr %v310, align 8
  %v312 = getelementptr inbounds %t26, ptr %v311, i32 0, i32 4
  %v313 = load ptr, ptr %v312, align 1
  %v314 = inttoptr i64 0 to ptr
  %v315 = icmp eq ptr %v313, %v314
  %v316 = icmp eq i1 %v315, false
  br i1 %v316, label %bb1, label %bb2
bb1:
  %v317 = load ptr, ptr %v310, align 8
  %v318 = getelementptr inbounds %t26, ptr %v317, i32 0, i32 4
  %v319 = load ptr, ptr %v318, align 1
  %v320 = bitcast ptr %v319 to ptr
  %v321 = inttoptr i64 0 to ptr
  %v322 = icmp eq ptr %v320, %v321
  br i1 %v322, label %bb4, label %bb3
bb2:
  br label %bb6
bb3:
  %v323 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v324 = load %t22, ptr %v323, align 8
  %v325 = getelementptr inbounds %t27, ptr %v320, i32 0, i32 0
  %v326 = load ptr, ptr %v325, align 1
  %v327 = getelementptr inbounds %t20, ptr %v326, i32 0, i32 3
  %v328 = load ptr, ptr %v327, align 1
  %v329 = bitcast ptr %v328 to ptr
  %v330 = getelementptr inbounds %t24, ptr %v329, i32 0, i32 231
  %v331 = load ptr, ptr %v330, align 1
  %v332 = bitcast ptr %v331 to ptr
  store [2 x i64] zeroinitializer, ptr %ca3.10.a1, align 8
  store %t22 %v324, ptr %ca3.10.a1, align 8
  %ca3.10.a1.v = load [2 x i64], ptr %ca3.10.a1, align 8
  call void %v332(ptr %v320, [2 x i64] %ca3.10.a1.v)
  br label %bb5
bb4:
  br label %bb5
bb5:
  br label %bb6
bb6:
  %v333 = load ptr, ptr %v310, align 8
  %v334 = bitcast ptr %v333 to ptr
  %v335 = getelementptr inbounds %t22, ptr @__tuzo_sel_dealloc, i32 0
  %v336 = load %t22, ptr %v335, align 8
  store [2 x i64] zeroinitializer, ptr %ca6.4.a1, align 8
  store %t22 %v336, ptr %ca6.4.a1, align 8
  %ca6.4.a1.v = load [2 x i64], ptr %ca6.4.a1, align 8
  call void @"CL_NPObject$IM_dealloc$A_0"(ptr %v334, [2 x i64] %ca6.4.a1.v)
  ret void
}

define weak ptr @"CL_NPDataNode$IM_key$A_0"(ptr %v655, [2 x i64] %a656) {
bb0:
  %v657 = alloca ptr
  %sp656 = alloca [2 x i64], align 8
  store [2 x i64] %a656, ptr %sp656, align 8
  %v656 = load %t22, ptr %sp656, align 8
  store ptr %v655, ptr %v657, align 8
  %v658 = load ptr, ptr %v657, align 8
  %v659 = getelementptr inbounds %t26, ptr %v658, i32 0, i32 2
  %v660 = load ptr, ptr %v659, align 1
  ret ptr %v660
}

define weak void @"CL_NPDataNode$IM_setKey$A_1"(ptr %v661, [2 x i64] %a662, ptr %v663) {
bb0:
  %v664 = alloca ptr
  %sp662 = alloca [2 x i64], align 8
  store [2 x i64] %a662, ptr %sp662, align 8
  %v662 = load %t22, ptr %sp662, align 8
  store ptr %v661, ptr %v664, align 8
  %v665 = load ptr, ptr %v664, align 8
  %v666 = getelementptr inbounds %t26, ptr %v665, i32 0, i32 2
  store ptr %v663, ptr %v666, align 1
  ret void
}

define weak ptr @"CL_NPDataNode$IM_value$A_0"(ptr %v667, [2 x i64] %a668) {
bb0:
  %v669 = alloca ptr
  %sp668 = alloca [2 x i64], align 8
  store [2 x i64] %a668, ptr %sp668, align 8
  %v668 = load %t22, ptr %sp668, align 8
  store ptr %v667, ptr %v669, align 8
  %v670 = load ptr, ptr %v669, align 8
  %v671 = getelementptr inbounds %t26, ptr %v670, i32 0, i32 3
  %v672 = load ptr, ptr %v671, align 1
  ret ptr %v672
}

define weak void @"CL_NPDataNode$IM_setValue$A_1"(ptr %v673, [2 x i64] %a674, ptr %v675) {
bb0:
  %v676 = alloca ptr
  %sp674 = alloca [2 x i64], align 8
  store [2 x i64] %a674, ptr %sp674, align 8
  %v674 = load %t22, ptr %sp674, align 8
  store ptr %v673, ptr %v676, align 8
  %v677 = load ptr, ptr %v676, align 8
  %v678 = getelementptr inbounds %t26, ptr %v677, i32 0, i32 3
  store ptr %v675, ptr %v678, align 1
  ret void
}

define weak ptr @"CL_NPDataNode$IM_nextNode$A_0"(ptr %v679, [2 x i64] %a680) {
bb0:
  %v681 = alloca ptr
  %sp680 = alloca [2 x i64], align 8
  store [2 x i64] %a680, ptr %sp680, align 8
  %v680 = load %t22, ptr %sp680, align 8
  store ptr %v679, ptr %v681, align 8
  %v682 = load ptr, ptr %v681, align 8
  %v683 = getelementptr inbounds %t26, ptr %v682, i32 0, i32 4
  %v684 = load ptr, ptr %v683, align 1
  ret ptr %v684
}

define weak void @"CL_NPDataNode$IM_setNextNode$A_1"(ptr %v685, [2 x i64] %a686, ptr %v687) {
bb0:
  %v688 = alloca ptr
  %sp686 = alloca [2 x i64], align 8
  store [2 x i64] %a686, ptr %sp686, align 8
  %v686 = load %t22, ptr %sp686, align 8
  store ptr %v685, ptr %v688, align 8
  %v689 = load ptr, ptr %v688, align 8
  %v690 = getelementptr inbounds %t26, ptr %v689, i32 0, i32 4
  store ptr %v687, ptr %v690, align 1
  ret void
}

define weak ptr @"CL_NPDataContainer$IM_initWithCapacity$A_1"(ptr %v337, [2 x i64] %a338, i32 %v339) {
bb0:
  %v340 = alloca ptr
  %sp338 = alloca [2 x i64], align 8
  store [2 x i64] %a338, ptr %sp338, align 8
  %v338 = load %t22, ptr %sp338, align 8
  %ca0.6.a1 = alloca [2 x i64], align 8
  store ptr %v337, ptr %v340, align 8
  %v341 = load ptr, ptr %v340, align 8
  %v342 = bitcast ptr %v341 to ptr
  %v343 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v344 = load %t22, ptr %v343, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.6.a1, align 8
  store %t22 %v344, ptr %ca0.6.a1, align 8
  %ca0.6.a1.v = load [2 x i64], ptr %ca0.6.a1, align 8
  %v345 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v342, [2 x i64] %ca0.6.a1.v)
  %v346 = bitcast ptr %v345 to ptr
  store ptr %v346, ptr %v340, align 8
  %v347 = load ptr, ptr %v340, align 8
  %v348 = inttoptr i64 0 to ptr
  %v349 = icmp eq ptr %v347, %v348
  %v350 = icmp eq i1 %v349, false
  br i1 %v350, label %bb1, label %bb2
bb1:
  %v351 = load ptr, ptr %v340, align 8
  %v352 = getelementptr inbounds %t30, ptr %v351, i32 0, i32 4
  store i32 %v339, ptr %v352, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v353 = load ptr, ptr %v340, align 8
  %v354 = getelementptr inbounds %t30, ptr %v353, i32 0, i32 3
  %v355 = add i32 0, 0
  store i32 %v355, ptr %v354, align 1
  %v356 = load ptr, ptr %v340, align 8
  %v357 = getelementptr inbounds %t30, ptr %v356, i32 0, i32 2
  %v358 = inttoptr i64 0 to ptr
  store ptr %v358, ptr %v357, align 1
  %v359 = load ptr, ptr %v340, align 8
  %v360 = getelementptr inbounds %t30, ptr %v359, i32 0, i32 5
  %v361 = inttoptr i64 0 to ptr
  store ptr %v361, ptr %v360, align 1
  %v362 = load ptr, ptr %v340, align 8
  %v363 = bitcast ptr %v362 to ptr
  ret ptr %v363
}

define weak i1 @"CL_NPDataContainer$IM_setObject$A_2$A_forKey"(ptr %v364, [2 x i64] %a365, ptr %v366, ptr %v367) {
bb0:
  %v368 = alloca ptr
  %v402 = alloca ptr
  %v408 = alloca ptr
  %sp365 = alloca [2 x i64], align 8
  store [2 x i64] %a365, ptr %sp365, align 8
  %v365 = load %t22, ptr %sp365, align 8
  %ca5.12.a1 = alloca [2 x i64], align 8
  %ca9.3.a1 = alloca [2 x i64], align 8
  %ca10.10.a1 = alloca [2 x i64], align 8
  %ca15.13.a1 = alloca [2 x i64], align 8
  %ca21.12.a1 = alloca [2 x i64], align 8
  store ptr %v364, ptr %v368, align 8
  %v369 = load ptr, ptr %v368, align 8
  %v370 = getelementptr inbounds %t30, ptr %v369, i32 0, i32 3
  %v371 = load i32, ptr %v370, align 1
  %v372 = load ptr, ptr %v368, align 8
  %v373 = getelementptr inbounds %t30, ptr %v372, i32 0, i32 4
  %v374 = load i32, ptr %v373, align 1
  %v375 = icmp slt i32 %v371, %v374
  %v376 = icmp eq i1 %v375, false
  br i1 %v376, label %bb1, label %bb2
bb1:
  %v377 = load ptr, ptr %v368, align 8
  %v378 = getelementptr inbounds %t30, ptr %v377, i32 0, i32 5
  %v379 = load ptr, ptr %v378, align 1
  %v380 = inttoptr i64 0 to ptr
  %v381 = icmp eq ptr %v379, %v380
  %v382 = icmp eq i1 %v381, false
  br i1 %v382, label %bb3, label %bb4
bb2:
  br label %bb9
bb3:
  %v383 = load ptr, ptr %v368, align 8
  %v384 = getelementptr inbounds %t30, ptr %v383, i32 0, i32 5
  %v385 = load ptr, ptr %v384, align 1
  %v386 = inttoptr i64 0 to ptr
  %v387 = icmp eq ptr %v385, %v386
  br i1 %v387, label %bb6, label %bb5
bb4:
  br label %bb8
bb5:
  %v388 = getelementptr inbounds %t22, ptr @__tuzo_sel_collectionDidReachCapacity_, i32 0
  %v389 = load %t22, ptr %v388, align 8
  %v390 = load ptr, ptr %v368, align 8
  %v391 = bitcast ptr %v390 to ptr
  %v392 = getelementptr inbounds %t27, ptr %v385, i32 0, i32 0
  %v393 = load ptr, ptr %v392, align 1
  %v394 = getelementptr inbounds %t20, ptr %v393, i32 0, i32 3
  %v395 = load ptr, ptr %v394, align 1
  %v396 = bitcast ptr %v395 to ptr
  %v397 = getelementptr inbounds %t24, ptr %v396, i32 0, i32 329
  %v398 = load ptr, ptr %v397, align 1
  %v399 = bitcast ptr %v398 to ptr
  store [2 x i64] zeroinitializer, ptr %ca5.12.a1, align 8
  store %t22 %v389, ptr %ca5.12.a1, align 8
  %ca5.12.a1.v = load [2 x i64], ptr %ca5.12.a1, align 8
  call void %v399(ptr %v385, [2 x i64] %ca5.12.a1.v, ptr %v391)
  br label %bb7
bb6:
  br label %bb7
bb7:
  br label %bb8
bb8:
  %v400 = add i32 0, 0
  %v401 = icmp ne i32 %v400, 0
  ret i1 %v401
bb9:
  %v403 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPDataNode", i32 0
  %v404 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v405 = load %t22, ptr %v404, align 8
  store [2 x i64] zeroinitializer, ptr %ca9.3.a1, align 8
  store %t22 %v405, ptr %ca9.3.a1, align 8
  %ca9.3.a1.v = load [2 x i64], ptr %ca9.3.a1, align 8
  %v406 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v403, [2 x i64] %ca9.3.a1.v)
  %v407 = bitcast ptr %v406 to ptr
  %v409 = inttoptr i64 0 to ptr
  %v410 = inttoptr i64 0 to ptr
  %v411 = icmp eq ptr %v407, %v410
  br i1 %v411, label %bb11, label %bb10
bb10:
  %v412 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithKey_value_, i32 0
  %v413 = load %t22, ptr %v412, align 8
  %v414 = getelementptr inbounds %t26, ptr %v407, i32 0, i32 0
  %v415 = load ptr, ptr %v414, align 1
  %v416 = getelementptr inbounds %t20, ptr %v415, i32 0, i32 3
  %v417 = load ptr, ptr %v416, align 1
  %v418 = bitcast ptr %v417 to ptr
  %v419 = getelementptr inbounds %t24, ptr %v418, i32 0, i32 332
  %v420 = load ptr, ptr %v419, align 1
  %v421 = bitcast ptr %v420 to ptr
  store [2 x i64] zeroinitializer, ptr %ca10.10.a1, align 8
  store %t22 %v413, ptr %ca10.10.a1, align 8
  %ca10.10.a1.v = load [2 x i64], ptr %ca10.10.a1, align 8
  %v422 = call ptr %v421(ptr %v407, [2 x i64] %ca10.10.a1.v, ptr %v367, ptr %v366)
  store ptr %v422, ptr %v408, align 8
  br label %bb12
bb11:
  store ptr %v409, ptr %v408, align 8
  br label %bb12
bb12:
  %v423 = load ptr, ptr %v408, align 8
  %v424 = bitcast ptr %v423 to ptr
  store ptr %v424, ptr %v402, align 8
  %v425 = load ptr, ptr %v368, align 8
  %v426 = getelementptr inbounds %t30, ptr %v425, i32 0, i32 2
  %v427 = load ptr, ptr %v426, align 1
  %v428 = inttoptr i64 0 to ptr
  %v429 = icmp eq ptr %v427, %v428
  %v430 = icmp eq i1 %v429, false
  br i1 %v430, label %bb13, label %bb14
bb13:
  %v431 = load ptr, ptr %v402, align 8
  %v432 = inttoptr i64 0 to ptr
  %v433 = icmp eq ptr %v431, %v432
  br i1 %v433, label %bb16, label %bb15
bb14:
  br label %bb18
bb15:
  %v434 = getelementptr inbounds %t22, ptr @__tuzo_sel_setNextNode_, i32 0
  %v435 = load %t22, ptr %v434, align 8
  %v436 = load ptr, ptr %v368, align 8
  %v437 = getelementptr inbounds %t30, ptr %v436, i32 0, i32 2
  %v438 = load ptr, ptr %v437, align 1
  %v439 = getelementptr inbounds %t26, ptr %v431, i32 0, i32 0
  %v440 = load ptr, ptr %v439, align 1
  %v441 = getelementptr inbounds %t20, ptr %v440, i32 0, i32 3
  %v442 = load ptr, ptr %v441, align 1
  %v443 = bitcast ptr %v442 to ptr
  %v444 = getelementptr inbounds %t24, ptr %v443, i32 0, i32 340
  %v445 = load ptr, ptr %v444, align 1
  %v446 = bitcast ptr %v445 to ptr
  store [2 x i64] zeroinitializer, ptr %ca15.13.a1, align 8
  store %t22 %v435, ptr %ca15.13.a1, align 8
  %ca15.13.a1.v = load [2 x i64], ptr %ca15.13.a1, align 8
  call void %v446(ptr %v431, [2 x i64] %ca15.13.a1.v, ptr %v438)
  br label %bb17
bb16:
  br label %bb17
bb17:
  br label %bb18
bb18:
  %v447 = load ptr, ptr %v368, align 8
  %v448 = getelementptr inbounds %t30, ptr %v447, i32 0, i32 2
  %v449 = load ptr, ptr %v402, align 8
  store ptr %v449, ptr %v448, align 1
  %v450 = load ptr, ptr %v368, align 8
  %v451 = getelementptr inbounds %t30, ptr %v450, i32 0, i32 3
  %v452 = load i32, ptr %v451, align 1
  %v453 = add i32 1, 0
  %v454 = add nsw i32 %v452, %v453
  store i32 %v454, ptr %v451, align 1
  %v455 = load ptr, ptr %v368, align 8
  %v456 = getelementptr inbounds %t30, ptr %v455, i32 0, i32 5
  %v457 = load ptr, ptr %v456, align 1
  %v458 = inttoptr i64 0 to ptr
  %v459 = icmp eq ptr %v457, %v458
  %v460 = icmp eq i1 %v459, false
  br i1 %v460, label %bb19, label %bb20
bb19:
  %v461 = load ptr, ptr %v368, align 8
  %v462 = getelementptr inbounds %t30, ptr %v461, i32 0, i32 5
  %v463 = load ptr, ptr %v462, align 1
  %v464 = inttoptr i64 0 to ptr
  %v465 = icmp eq ptr %v463, %v464
  br i1 %v465, label %bb22, label %bb21
bb20:
  br label %bb24
bb21:
  %v466 = getelementptr inbounds %t22, ptr @__tuzo_sel_collection_didAddItem_, i32 0
  %v467 = load %t22, ptr %v466, align 8
  %v468 = load ptr, ptr %v368, align 8
  %v469 = bitcast ptr %v468 to ptr
  %v470 = getelementptr inbounds %t27, ptr %v463, i32 0, i32 0
  %v471 = load ptr, ptr %v470, align 1
  %v472 = getelementptr inbounds %t20, ptr %v471, i32 0, i32 3
  %v473 = load ptr, ptr %v472, align 1
  %v474 = bitcast ptr %v473 to ptr
  %v475 = getelementptr inbounds %t24, ptr %v474, i32 0, i32 330
  %v476 = load ptr, ptr %v475, align 1
  %v477 = bitcast ptr %v476 to ptr
  store [2 x i64] zeroinitializer, ptr %ca21.12.a1, align 8
  store %t22 %v467, ptr %ca21.12.a1, align 8
  %ca21.12.a1.v = load [2 x i64], ptr %ca21.12.a1, align 8
  call void %v477(ptr %v463, [2 x i64] %ca21.12.a1.v, ptr %v469, ptr %v366)
  br label %bb23
bb22:
  br label %bb23
bb23:
  br label %bb24
bb24:
  %v478 = add i32 1, 0
  %v479 = icmp ne i32 %v478, 0
  ret i1 %v479
}

define weak ptr @"CL_NPDataContainer$IM_objectForKey$A_1"(ptr %v480, [2 x i64] %a481, ptr %v482) {
bb0:
  %v483 = alloca ptr
  %v484 = alloca ptr
  %v489 = alloca ptr
  %v509 = alloca ptr
  %v526 = alloca ptr
  %sp481 = alloca [2 x i64], align 8
  store [2 x i64] %a481, ptr %sp481, align 8
  %v481 = load %t22, ptr %sp481, align 8
  %ca5.10.a1 = alloca [2 x i64], align 8
  %ca10.10.a1 = alloca [2 x i64], align 8
  %ca14.10.a1 = alloca [2 x i64], align 8
  store ptr %v480, ptr %v483, align 8
  %v485 = load ptr, ptr %v483, align 8
  %v486 = getelementptr inbounds %t30, ptr %v485, i32 0, i32 2
  %v487 = load ptr, ptr %v486, align 1
  store ptr %v487, ptr %v484, align 8
  br label %bb1
bb1:
  %v542 = load ptr, ptr %v484, align 8
  %v543 = inttoptr i64 0 to ptr
  %v544 = icmp eq ptr %v542, %v543
  %v545 = icmp eq i1 %v544, false
  br i1 %v545, label %bb2, label %bb4
bb2:
  %v488 = load ptr, ptr %v484, align 8
  %v490 = inttoptr i64 0 to ptr
  %v491 = inttoptr i64 0 to ptr
  %v492 = icmp eq ptr %v488, %v491
  br i1 %v492, label %bb6, label %bb5
bb3:
  unreachable
bb4:
  %v546 = inttoptr i64 0 to ptr
  ret ptr %v546
bb5:
  %v493 = getelementptr inbounds %t22, ptr @__tuzo_sel_key, i32 0
  %v494 = load %t22, ptr %v493, align 8
  %v495 = getelementptr inbounds %t26, ptr %v488, i32 0, i32 0
  %v496 = load ptr, ptr %v495, align 1
  %v497 = getelementptr inbounds %t20, ptr %v496, i32 0, i32 3
  %v498 = load ptr, ptr %v497, align 1
  %v499 = bitcast ptr %v498 to ptr
  %v500 = getelementptr inbounds %t24, ptr %v499, i32 0, i32 182
  %v501 = load ptr, ptr %v500, align 1
  %v502 = bitcast ptr %v501 to ptr
  store [2 x i64] zeroinitializer, ptr %ca5.10.a1, align 8
  store %t22 %v494, ptr %ca5.10.a1, align 8
  %ca5.10.a1.v = load [2 x i64], ptr %ca5.10.a1, align 8
  %v503 = call ptr %v502(ptr %v488, [2 x i64] %ca5.10.a1.v)
  store ptr %v503, ptr %v489, align 8
  br label %bb7
bb6:
  store ptr %v490, ptr %v489, align 8
  br label %bb7
bb7:
  %v504 = load ptr, ptr %v489, align 8
  %v505 = call i32 @strcmp(ptr %v504, ptr %v482)
  %v506 = add i32 0, 0
  %v507 = icmp eq i32 %v505, %v506
  br i1 %v507, label %bb8, label %bb9
bb8:
  %v508 = load ptr, ptr %v484, align 8
  %v510 = inttoptr i64 0 to ptr
  %v511 = inttoptr i64 0 to ptr
  %v512 = icmp eq ptr %v508, %v511
  br i1 %v512, label %bb11, label %bb10
bb9:
  br label %bb13
bb10:
  %v513 = getelementptr inbounds %t22, ptr @__tuzo_sel_value, i32 0
  %v514 = load %t22, ptr %v513, align 8
  %v515 = getelementptr inbounds %t26, ptr %v508, i32 0, i32 0
  %v516 = load ptr, ptr %v515, align 1
  %v517 = getelementptr inbounds %t20, ptr %v516, i32 0, i32 3
  %v518 = load ptr, ptr %v517, align 1
  %v519 = bitcast ptr %v518 to ptr
  %v520 = getelementptr inbounds %t24, ptr %v519, i32 0, i32 342
  %v521 = load ptr, ptr %v520, align 1
  %v522 = bitcast ptr %v521 to ptr
  store [2 x i64] zeroinitializer, ptr %ca10.10.a1, align 8
  store %t22 %v514, ptr %ca10.10.a1, align 8
  %ca10.10.a1.v = load [2 x i64], ptr %ca10.10.a1, align 8
  %v523 = call ptr %v522(ptr %v508, [2 x i64] %ca10.10.a1.v)
  store ptr %v523, ptr %v509, align 8
  br label %bb12
bb11:
  store ptr %v510, ptr %v509, align 8
  br label %bb12
bb12:
  %v524 = load ptr, ptr %v509, align 8
  ret ptr %v524
bb13:
  %v525 = load ptr, ptr %v484, align 8
  %v527 = inttoptr i64 0 to ptr
  %v528 = inttoptr i64 0 to ptr
  %v529 = icmp eq ptr %v525, %v528
  br i1 %v529, label %bb15, label %bb14
bb14:
  %v530 = getelementptr inbounds %t22, ptr @__tuzo_sel_nextNode, i32 0
  %v531 = load %t22, ptr %v530, align 8
  %v532 = getelementptr inbounds %t26, ptr %v525, i32 0, i32 0
  %v533 = load ptr, ptr %v532, align 1
  %v534 = getelementptr inbounds %t20, ptr %v533, i32 0, i32 3
  %v535 = load ptr, ptr %v534, align 1
  %v536 = bitcast ptr %v535 to ptr
  %v537 = getelementptr inbounds %t24, ptr %v536, i32 0, i32 335
  %v538 = load ptr, ptr %v537, align 1
  %v539 = bitcast ptr %v538 to ptr
  store [2 x i64] zeroinitializer, ptr %ca14.10.a1, align 8
  store %t22 %v531, ptr %ca14.10.a1, align 8
  %ca14.10.a1.v = load [2 x i64], ptr %ca14.10.a1, align 8
  %v540 = call ptr %v539(ptr %v525, [2 x i64] %ca14.10.a1.v)
  store ptr %v540, ptr %v526, align 8
  br label %bb16
bb15:
  store ptr %v527, ptr %v526, align 8
  br label %bb16
bb16:
  %v541 = load ptr, ptr %v526, align 8
  store ptr %v541, ptr %v484, align 8
  br label %bb1
}

define weak void @"CL_NPDataContainer$IM_performSelectorTest$A_1"(ptr %v547, [2 x i64] %a548, ptr %v549) {
bb0:
  %v550 = alloca ptr
  %sp548 = alloca [2 x i64], align 8
  store [2 x i64] %a548, ptr %sp548, align 8
  %v548 = load %t22, ptr %sp548, align 8
  store ptr %v547, ptr %v550, align 8
  %v551 = getelementptr inbounds [62 x i8], ptr @.g48, i64 0, i64 0
  %v552 = call i32 (ptr, ...) @printf(ptr %v551, ptr %v549)
  ret void
}

define weak void @"CL_NPDataContainer$IM_dealloc$A_0"(ptr %v553, [2 x i64] %a554) {
bb0:
  %v555 = alloca ptr
  %sp554 = alloca [2 x i64], align 8
  store [2 x i64] %a554, ptr %sp554, align 8
  %v554 = load %t22, ptr %sp554, align 8
  %ca3.10.a1 = alloca [2 x i64], align 8
  %ca6.4.a1 = alloca [2 x i64], align 8
  store ptr %v553, ptr %v555, align 8
  %v556 = load ptr, ptr %v555, align 8
  %v557 = getelementptr inbounds %t30, ptr %v556, i32 0, i32 2
  %v558 = load ptr, ptr %v557, align 1
  %v559 = inttoptr i64 0 to ptr
  %v560 = icmp eq ptr %v558, %v559
  %v561 = icmp eq i1 %v560, false
  br i1 %v561, label %bb1, label %bb2
bb1:
  %v562 = load ptr, ptr %v555, align 8
  %v563 = getelementptr inbounds %t30, ptr %v562, i32 0, i32 2
  %v564 = load ptr, ptr %v563, align 1
  %v565 = bitcast ptr %v564 to ptr
  %v566 = inttoptr i64 0 to ptr
  %v567 = icmp eq ptr %v565, %v566
  br i1 %v567, label %bb4, label %bb3
bb2:
  br label %bb6
bb3:
  %v568 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v569 = load %t22, ptr %v568, align 8
  %v570 = getelementptr inbounds %t27, ptr %v565, i32 0, i32 0
  %v571 = load ptr, ptr %v570, align 1
  %v572 = getelementptr inbounds %t20, ptr %v571, i32 0, i32 3
  %v573 = load ptr, ptr %v572, align 1
  %v574 = bitcast ptr %v573 to ptr
  %v575 = getelementptr inbounds %t24, ptr %v574, i32 0, i32 231
  %v576 = load ptr, ptr %v575, align 1
  %v577 = bitcast ptr %v576 to ptr
  store [2 x i64] zeroinitializer, ptr %ca3.10.a1, align 8
  store %t22 %v569, ptr %ca3.10.a1, align 8
  %ca3.10.a1.v = load [2 x i64], ptr %ca3.10.a1, align 8
  call void %v577(ptr %v565, [2 x i64] %ca3.10.a1.v)
  br label %bb5
bb4:
  br label %bb5
bb5:
  br label %bb6
bb6:
  %v578 = load ptr, ptr %v555, align 8
  %v579 = bitcast ptr %v578 to ptr
  %v580 = getelementptr inbounds %t22, ptr @__tuzo_sel_dealloc, i32 0
  %v581 = load %t22, ptr %v580, align 8
  store [2 x i64] zeroinitializer, ptr %ca6.4.a1, align 8
  store %t22 %v581, ptr %ca6.4.a1, align 8
  %ca6.4.a1.v = load [2 x i64], ptr %ca6.4.a1, align 8
  call void @"CL_NPObject$IM_dealloc$A_0"(ptr %v579, [2 x i64] %ca6.4.a1.v)
  ret void
}

define weak i32 @"CL_NPDataContainer$IM_maxCapacity$A_0"(ptr %v691, [2 x i64] %a692) {
bb0:
  %v693 = alloca ptr
  %sp692 = alloca [2 x i64], align 8
  store [2 x i64] %a692, ptr %sp692, align 8
  %v692 = load %t22, ptr %sp692, align 8
  store ptr %v691, ptr %v693, align 8
  %v694 = load ptr, ptr %v693, align 8
  %v695 = getelementptr inbounds %t30, ptr %v694, i32 0, i32 4
  %v696 = load i32, ptr %v695, align 1
  ret i32 %v696
}

define weak void @"CL_NPDataContainer$IM_setMaxCapacity$A_1"(ptr %v697, [2 x i64] %a698, i32 %v699) {
bb0:
  %v700 = alloca ptr
  %sp698 = alloca [2 x i64], align 8
  store [2 x i64] %a698, ptr %sp698, align 8
  %v698 = load %t22, ptr %sp698, align 8
  store ptr %v697, ptr %v700, align 8
  %v701 = load ptr, ptr %v700, align 8
  %v702 = getelementptr inbounds %t30, ptr %v701, i32 0, i32 4
  store i32 %v699, ptr %v702, align 1
  ret void
}

define weak i32 @"CL_NPDataContainer$IM_count$A_0"(ptr %v703, [2 x i64] %a704) {
bb0:
  %v705 = alloca ptr
  %sp704 = alloca [2 x i64], align 8
  store [2 x i64] %a704, ptr %sp704, align 8
  %v704 = load %t22, ptr %sp704, align 8
  store ptr %v703, ptr %v705, align 8
  %v706 = load ptr, ptr %v705, align 8
  %v707 = getelementptr inbounds %t30, ptr %v706, i32 0, i32 3
  %v708 = load i32, ptr %v707, align 1
  ret i32 %v708
}

define weak ptr @"CL_NPDataContainer$IM_delegate$A_0"(ptr %v709, [2 x i64] %a710) {
bb0:
  %v711 = alloca ptr
  %sp710 = alloca [2 x i64], align 8
  store [2 x i64] %a710, ptr %sp710, align 8
  %v710 = load %t22, ptr %sp710, align 8
  store ptr %v709, ptr %v711, align 8
  %v712 = load ptr, ptr %v711, align 8
  %v713 = getelementptr inbounds %t30, ptr %v712, i32 0, i32 5
  %v714 = load ptr, ptr %v713, align 1
  ret ptr %v714
}

define weak void @"CL_NPDataContainer$IM_setDelegate$A_1"(ptr %v715, [2 x i64] %a716, ptr %v717) {
bb0:
  %v718 = alloca ptr
  %sp716 = alloca [2 x i64], align 8
  store [2 x i64] %a716, ptr %sp716, align 8
  %v716 = load %t22, ptr %sp716, align 8
  store ptr %v715, ptr %v718, align 8
  %v719 = load ptr, ptr %v718, align 8
  %v720 = getelementptr inbounds %t30, ptr %v719, i32 0, i32 5
  store ptr %v717, ptr %v720, align 1
  ret void
}

define weak ptr @"CL_NPCollectionInspector$IM_initWithName$A_1"(ptr %v582, [2 x i64] %a583, ptr %v584) {
bb0:
  %v585 = alloca ptr
  %sp583 = alloca [2 x i64], align 8
  store [2 x i64] %a583, ptr %sp583, align 8
  %v583 = load %t22, ptr %sp583, align 8
  %ca0.6.a1 = alloca [2 x i64], align 8
  store ptr %v582, ptr %v585, align 8
  %v586 = load ptr, ptr %v585, align 8
  %v587 = bitcast ptr %v586 to ptr
  %v588 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v589 = load %t22, ptr %v588, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.6.a1, align 8
  store %t22 %v589, ptr %ca0.6.a1, align 8
  %ca0.6.a1.v = load [2 x i64], ptr %ca0.6.a1, align 8
  %v590 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v587, [2 x i64] %ca0.6.a1.v)
  %v591 = bitcast ptr %v590 to ptr
  store ptr %v591, ptr %v585, align 8
  %v592 = load ptr, ptr %v585, align 8
  %v593 = inttoptr i64 0 to ptr
  %v594 = icmp eq ptr %v592, %v593
  %v595 = icmp eq i1 %v594, false
  br i1 %v595, label %bb1, label %bb2
bb1:
  %v596 = load ptr, ptr %v585, align 8
  %v597 = getelementptr inbounds %t32, ptr %v596, i32 0, i32 2
  store ptr %v584, ptr %v597, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v598 = load ptr, ptr %v585, align 8
  %v599 = bitcast ptr %v598 to ptr
  ret ptr %v599
}

define weak void @"CL_NPCollectionInspector$IM_collectionDidReachCapacity$A_1"(ptr %v600, [2 x i64] %a601, ptr %v602) {
bb0:
  %v603 = alloca ptr
  %v604 = alloca ptr
  %v611 = alloca i32
  %v628 = alloca i32
  %sp601 = alloca [2 x i64], align 8
  store [2 x i64] %a601, ptr %sp601, align 8
  %v601 = load %t22, ptr %sp601, align 8
  %ca1.10.a1 = alloca [2 x i64], align 8
  %ca4.10.a1 = alloca [2 x i64], align 8
  store ptr %v600, ptr %v603, align 8
  %v605 = bitcast ptr %v602 to ptr
  store ptr %v605, ptr %v604, align 8
  %v606 = getelementptr inbounds [72 x i8], ptr @.g49, i64 0, i64 0
  %v607 = load ptr, ptr %v603, align 8
  %v608 = getelementptr inbounds %t32, ptr %v607, i32 0, i32 2
  %v609 = load ptr, ptr %v608, align 1
  %v610 = load ptr, ptr %v604, align 8
  %v612 = bitcast i32 0 to i32
  %v613 = inttoptr i64 0 to ptr
  %v614 = icmp eq ptr %v610, %v613
  br i1 %v614, label %bb2, label %bb1
bb1:
  %v615 = getelementptr inbounds %t22, ptr @__tuzo_sel_count, i32 0
  %v616 = load %t22, ptr %v615, align 8
  %v617 = getelementptr inbounds %t30, ptr %v610, i32 0, i32 0
  %v618 = load ptr, ptr %v617, align 1
  %v619 = getelementptr inbounds %t20, ptr %v618, i32 0, i32 3
  %v620 = load ptr, ptr %v619, align 1
  %v621 = bitcast ptr %v620 to ptr
  %v622 = getelementptr inbounds %t24, ptr %v621, i32 0, i32 53
  %v623 = load ptr, ptr %v622, align 1
  %v624 = bitcast ptr %v623 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.10.a1, align 8
  store %t22 %v616, ptr %ca1.10.a1, align 8
  %ca1.10.a1.v = load [2 x i64], ptr %ca1.10.a1, align 8
  %v625 = call i32 %v624(ptr %v610, [2 x i64] %ca1.10.a1.v)
  store i32 %v625, ptr %v611, align 4
  br label %bb3
bb2:
  store i32 %v612, ptr %v611, align 4
  br label %bb3
bb3:
  %v626 = load i32, ptr %v611, align 4
  %v627 = load ptr, ptr %v604, align 8
  %v629 = bitcast i32 0 to i32
  %v630 = inttoptr i64 0 to ptr
  %v631 = icmp eq ptr %v627, %v630
  br i1 %v631, label %bb5, label %bb4
bb4:
  %v632 = getelementptr inbounds %t22, ptr @__tuzo_sel_maxCapacity, i32 0
  %v633 = load %t22, ptr %v632, align 8
  %v634 = getelementptr inbounds %t30, ptr %v627, i32 0, i32 0
  %v635 = load ptr, ptr %v634, align 1
  %v636 = getelementptr inbounds %t20, ptr %v635, i32 0, i32 3
  %v637 = load ptr, ptr %v636, align 1
  %v638 = bitcast ptr %v637 to ptr
  %v639 = getelementptr inbounds %t24, ptr %v638, i32 0, i32 334
  %v640 = load ptr, ptr %v639, align 1
  %v641 = bitcast ptr %v640 to ptr
  store [2 x i64] zeroinitializer, ptr %ca4.10.a1, align 8
  store %t22 %v633, ptr %ca4.10.a1, align 8
  %ca4.10.a1.v = load [2 x i64], ptr %ca4.10.a1, align 8
  %v642 = call i32 %v641(ptr %v627, [2 x i64] %ca4.10.a1.v)
  store i32 %v642, ptr %v628, align 4
  br label %bb6
bb5:
  store i32 %v629, ptr %v628, align 4
  br label %bb6
bb6:
  %v643 = load i32, ptr %v628, align 4
  %v644 = call i32 (ptr, ...) @printf(ptr %v606, ptr %v609, i32 %v626, i32 %v643)
  ret void
}

define weak void @"CL_NPCollectionInspector$IM_collection$A_2$A_didAddItem"(ptr %v645, [2 x i64] %a646, ptr %v647, ptr %v648) {
bb0:
  %v649 = alloca ptr
  %sp646 = alloca [2 x i64], align 8
  store [2 x i64] %a646, ptr %sp646, align 8
  %v646 = load %t22, ptr %sp646, align 8
  store ptr %v645, ptr %v649, align 8
  %v650 = getelementptr inbounds [60 x i8], ptr @.g54, i64 0, i64 0
  %v651 = load ptr, ptr %v649, align 8
  %v652 = getelementptr inbounds %t32, ptr %v651, i32 0, i32 2
  %v653 = load ptr, ptr %v652, align 1
  %v654 = call i32 (ptr, ...) @printf(ptr %v650, ptr %v653, ptr %v648)
  ret void
}

define i32 @main(i32 %v0, ptr %v1) {
bb0:
  %v5 = alloca ptr
  %v11 = alloca ptr
  %v29 = alloca ptr
  %v35 = alloca ptr
  %v68 = alloca ptr
  %v73 = alloca ptr
  %v89 = alloca ptr
  %v94 = alloca ptr
  %v110 = alloca ptr
  %v115 = alloca ptr
  %v134 = alloca i1
  %v154 = alloca i1
  %v173 = alloca i1
  %v175 = alloca i1
  %ca0.20.a1 = alloca [2 x i64], align 8
  %ca1.11.a1 = alloca [2 x i64], align 8
  %ca3.6.a1 = alloca [2 x i64], align 8
  %ca4.11.a1 = alloca [2 x i64], align 8
  %ca7.12.a1 = alloca [2 x i64], align 8
  %ca9.3.a1 = alloca [2 x i64], align 8
  %ca10.10.a1 = alloca [2 x i64], align 8
  %ca12.5.a1 = alloca [2 x i64], align 8
  %ca13.10.a1 = alloca [2 x i64], align 8
  %ca15.5.a1 = alloca [2 x i64], align 8
  %ca16.10.a1 = alloca [2 x i64], align 8
  %ca19.12.a1 = alloca [2 x i64], align 8
  %ca22.12.a1 = alloca [2 x i64], align 8
  %ca25.12.a1 = alloca [2 x i64], align 8
  %ca31.11.a1 = alloca [2 x i64], align 8
  %ca34.10.a1 = alloca [2 x i64], align 8
  %ca37.10.a1 = alloca [2 x i64], align 8
  %ca40.10.a1 = alloca [2 x i64], align 8
  %ca43.10.a1 = alloca [2 x i64], align 8
  %ca46.10.a1 = alloca [2 x i64], align 8
  %v2 = call ptr @tuzo_autoreleasepool_push()
  %v3 = getelementptr inbounds [61 x i8], ptr @.g0, i64 0, i64 0
  %v4 = call i32 (ptr, ...) @printf(ptr %v3)
  %v6 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPCollectionInspector", i32 0
  %v7 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v8 = load %t22, ptr %v7, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.20.a1, align 8
  store %t22 %v8, ptr %ca0.20.a1, align 8
  %ca0.20.a1.v = load [2 x i64], ptr %ca0.20.a1, align 8
  %v9 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v6, [2 x i64] %ca0.20.a1.v)
  %v10 = bitcast ptr %v9 to ptr
  %v12 = inttoptr i64 0 to ptr
  %v13 = inttoptr i64 0 to ptr
  %v14 = icmp eq ptr %v10, %v13
  br i1 %v14, label %bb2, label %bb1
bb1:
  %v15 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithName_, i32 0
  %v16 = load %t22, ptr %v15, align 8
  %v17 = getelementptr inbounds [16 x i8], ptr @.g6, i64 0, i64 0
  %v18 = getelementptr inbounds %t32, ptr %v10, i32 0, i32 0
  %v19 = load ptr, ptr %v18, align 1
  %v20 = getelementptr inbounds %t20, ptr %v19, i32 0, i32 3
  %v21 = load ptr, ptr %v20, align 1
  %v22 = bitcast ptr %v21 to ptr
  %v23 = getelementptr inbounds %t24, ptr %v22, i32 0, i32 333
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
  %v30 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPDataContainer", i32 0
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
  %v39 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithCapacity_, i32 0
  %v40 = load %t22, ptr %v39, align 8
  %v41 = add i32 2, 0
  %v42 = getelementptr inbounds %t30, ptr %v34, i32 0, i32 0
  %v43 = load ptr, ptr %v42, align 1
  %v44 = getelementptr inbounds %t20, ptr %v43, i32 0, i32 3
  %v45 = load ptr, ptr %v44, align 1
  %v46 = bitcast ptr %v45 to ptr
  %v47 = getelementptr inbounds %t24, ptr %v46, i32 0, i32 132
  %v48 = load ptr, ptr %v47, align 1
  %v49 = bitcast ptr %v48 to ptr
  store [2 x i64] zeroinitializer, ptr %ca4.11.a1, align 8
  store %t22 %v40, ptr %ca4.11.a1, align 8
  %ca4.11.a1.v = load [2 x i64], ptr %ca4.11.a1, align 8
  %v50 = call ptr %v49(ptr %v34, [2 x i64] %ca4.11.a1.v, i32 %v41)
  store ptr %v50, ptr %v35, align 8
  br label %bb6
bb5:
  store ptr %v36, ptr %v35, align 8
  br label %bb6
bb6:
  %v51 = load ptr, ptr %v35, align 8
  %v52 = bitcast ptr %v51 to ptr
  store ptr %v52, ptr %v29, align 8
  %v53 = load ptr, ptr %v29, align 8
  %v54 = inttoptr i64 0 to ptr
  %v55 = icmp eq ptr %v53, %v54
  br i1 %v55, label %bb8, label %bb7
bb7:
  %v56 = getelementptr inbounds %t22, ptr @__tuzo_sel_setDelegate_, i32 0
  %v57 = load %t22, ptr %v56, align 8
  %v58 = load ptr, ptr %v5, align 8
  %v59 = bitcast ptr %v58 to ptr
  %v60 = getelementptr inbounds %t30, ptr %v53, i32 0, i32 0
  %v61 = load ptr, ptr %v60, align 1
  %v62 = getelementptr inbounds %t20, ptr %v61, i32 0, i32 3
  %v63 = load ptr, ptr %v62, align 1
  %v64 = bitcast ptr %v63 to ptr
  %v65 = getelementptr inbounds %t24, ptr %v64, i32 0, i32 337
  %v66 = load ptr, ptr %v65, align 1
  %v67 = bitcast ptr %v66 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.12.a1, align 8
  store %t22 %v57, ptr %ca7.12.a1, align 8
  %ca7.12.a1.v = load [2 x i64], ptr %ca7.12.a1, align 8
  call void %v67(ptr %v53, [2 x i64] %ca7.12.a1.v, ptr %v59)
  br label %bb9
bb8:
  br label %bb9
bb9:
  %v69 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPObject", i32 0
  %v70 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v71 = load %t22, ptr %v70, align 8
  store [2 x i64] zeroinitializer, ptr %ca9.3.a1, align 8
  store %t22 %v71, ptr %ca9.3.a1, align 8
  %ca9.3.a1.v = load [2 x i64], ptr %ca9.3.a1, align 8
  %v72 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v69, [2 x i64] %ca9.3.a1.v)
  %v74 = inttoptr i64 0 to ptr
  %v75 = inttoptr i64 0 to ptr
  %v76 = icmp eq ptr %v72, %v75
  br i1 %v76, label %bb11, label %bb10
bb10:
  %v77 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v78 = load %t22, ptr %v77, align 8
  %v79 = getelementptr inbounds %t27, ptr %v72, i32 0, i32 0
  %v80 = load ptr, ptr %v79, align 1
  %v81 = getelementptr inbounds %t20, ptr %v80, i32 0, i32 3
  %v82 = load ptr, ptr %v81, align 1
  %v83 = bitcast ptr %v82 to ptr
  %v84 = getelementptr inbounds %t24, ptr %v83, i32 0, i32 125
  %v85 = load ptr, ptr %v84, align 1
  %v86 = bitcast ptr %v85 to ptr
  store [2 x i64] zeroinitializer, ptr %ca10.10.a1, align 8
  store %t22 %v78, ptr %ca10.10.a1, align 8
  %ca10.10.a1.v = load [2 x i64], ptr %ca10.10.a1, align 8
  %v87 = call ptr %v86(ptr %v72, [2 x i64] %ca10.10.a1.v)
  store ptr %v87, ptr %v73, align 8
  br label %bb12
bb11:
  store ptr %v74, ptr %v73, align 8
  br label %bb12
bb12:
  %v88 = load ptr, ptr %v73, align 8
  store ptr %v88, ptr %v68, align 8
  %v90 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPObject", i32 0
  %v91 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v92 = load %t22, ptr %v91, align 8
  store [2 x i64] zeroinitializer, ptr %ca12.5.a1, align 8
  store %t22 %v92, ptr %ca12.5.a1, align 8
  %ca12.5.a1.v = load [2 x i64], ptr %ca12.5.a1, align 8
  %v93 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v90, [2 x i64] %ca12.5.a1.v)
  %v95 = inttoptr i64 0 to ptr
  %v96 = inttoptr i64 0 to ptr
  %v97 = icmp eq ptr %v93, %v96
  br i1 %v97, label %bb14, label %bb13
bb13:
  %v98 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v99 = load %t22, ptr %v98, align 8
  %v100 = getelementptr inbounds %t27, ptr %v93, i32 0, i32 0
  %v101 = load ptr, ptr %v100, align 1
  %v102 = getelementptr inbounds %t20, ptr %v101, i32 0, i32 3
  %v103 = load ptr, ptr %v102, align 1
  %v104 = bitcast ptr %v103 to ptr
  %v105 = getelementptr inbounds %t24, ptr %v104, i32 0, i32 125
  %v106 = load ptr, ptr %v105, align 1
  %v107 = bitcast ptr %v106 to ptr
  store [2 x i64] zeroinitializer, ptr %ca13.10.a1, align 8
  store %t22 %v99, ptr %ca13.10.a1, align 8
  %ca13.10.a1.v = load [2 x i64], ptr %ca13.10.a1, align 8
  %v108 = call ptr %v107(ptr %v93, [2 x i64] %ca13.10.a1.v)
  store ptr %v108, ptr %v94, align 8
  br label %bb15
bb14:
  store ptr %v95, ptr %v94, align 8
  br label %bb15
bb15:
  %v109 = load ptr, ptr %v94, align 8
  store ptr %v109, ptr %v89, align 8
  %v111 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_NPObject", i32 0
  %v112 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v113 = load %t22, ptr %v112, align 8
  store [2 x i64] zeroinitializer, ptr %ca15.5.a1, align 8
  store %t22 %v113, ptr %ca15.5.a1, align 8
  %ca15.5.a1.v = load [2 x i64], ptr %ca15.5.a1, align 8
  %v114 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v111, [2 x i64] %ca15.5.a1.v)
  %v116 = inttoptr i64 0 to ptr
  %v117 = inttoptr i64 0 to ptr
  %v118 = icmp eq ptr %v114, %v117
  br i1 %v118, label %bb17, label %bb16
bb16:
  %v119 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v120 = load %t22, ptr %v119, align 8
  %v121 = getelementptr inbounds %t27, ptr %v114, i32 0, i32 0
  %v122 = load ptr, ptr %v121, align 1
  %v123 = getelementptr inbounds %t20, ptr %v122, i32 0, i32 3
  %v124 = load ptr, ptr %v123, align 1
  %v125 = bitcast ptr %v124 to ptr
  %v126 = getelementptr inbounds %t24, ptr %v125, i32 0, i32 125
  %v127 = load ptr, ptr %v126, align 1
  %v128 = bitcast ptr %v127 to ptr
  store [2 x i64] zeroinitializer, ptr %ca16.10.a1, align 8
  store %t22 %v120, ptr %ca16.10.a1, align 8
  %ca16.10.a1.v = load [2 x i64], ptr %ca16.10.a1, align 8
  %v129 = call ptr %v128(ptr %v114, [2 x i64] %ca16.10.a1.v)
  store ptr %v129, ptr %v115, align 8
  br label %bb18
bb17:
  store ptr %v116, ptr %v115, align 8
  br label %bb18
bb18:
  %v130 = load ptr, ptr %v115, align 8
  store ptr %v130, ptr %v110, align 8
  %v131 = getelementptr inbounds [30 x i8], ptr @.g15, i64 0, i64 0
  %v132 = call i32 (ptr, ...) @printf(ptr %v131)
  %v133 = load ptr, ptr %v29, align 8
  %v135 = inttoptr i64 0 to ptr
  %v136 = icmp eq ptr %v133, %v135
  br i1 %v136, label %bb20, label %bb19
bb19:
  %v137 = getelementptr inbounds %t22, ptr @__tuzo_sel_setObject_forKey_, i32 0
  %v138 = load %t22, ptr %v137, align 8
  %v139 = load ptr, ptr %v68, align 8
  %v140 = getelementptr inbounds [12 x i8], ptr @.g18, i64 0, i64 0
  %v141 = getelementptr inbounds %t30, ptr %v133, i32 0, i32 0
  %v142 = load ptr, ptr %v141, align 1
  %v143 = getelementptr inbounds %t20, ptr %v142, i32 0, i32 3
  %v144 = load ptr, ptr %v143, align 1
  %v145 = bitcast ptr %v144 to ptr
  %v146 = getelementptr inbounds %t24, ptr %v145, i32 0, i32 275
  %v147 = load ptr, ptr %v146, align 1
  %v148 = bitcast ptr %v147 to ptr
  store [2 x i64] zeroinitializer, ptr %ca19.12.a1, align 8
  store %t22 %v138, ptr %ca19.12.a1, align 8
  %ca19.12.a1.v = load [2 x i64], ptr %ca19.12.a1, align 8
  %v149 = call i1 %v148(ptr %v133, [2 x i64] %ca19.12.a1.v, ptr %v139, ptr %v140)
  store i1 %v149, ptr %v134, align 1
  br label %bb21
bb20:
  store i1 false, ptr %v134, align 1
  br label %bb21
bb21:
  %v150 = load i1, ptr %v134, align 1
  %v151 = getelementptr inbounds [31 x i8], ptr @.g19, i64 0, i64 0
  %v152 = call i32 (ptr, ...) @printf(ptr %v151)
  %v153 = load ptr, ptr %v29, align 8
  %v155 = inttoptr i64 0 to ptr
  %v156 = icmp eq ptr %v153, %v155
  br i1 %v156, label %bb23, label %bb22
bb22:
  %v157 = getelementptr inbounds %t22, ptr @__tuzo_sel_setObject_forKey_, i32 0
  %v158 = load %t22, ptr %v157, align 8
  %v159 = load ptr, ptr %v89, align 8
  %v160 = getelementptr inbounds [12 x i8], ptr @.g20, i64 0, i64 0
  %v161 = getelementptr inbounds %t30, ptr %v153, i32 0, i32 0
  %v162 = load ptr, ptr %v161, align 1
  %v163 = getelementptr inbounds %t20, ptr %v162, i32 0, i32 3
  %v164 = load ptr, ptr %v163, align 1
  %v165 = bitcast ptr %v164 to ptr
  %v166 = getelementptr inbounds %t24, ptr %v165, i32 0, i32 275
  %v167 = load ptr, ptr %v166, align 1
  %v168 = bitcast ptr %v167 to ptr
  store [2 x i64] zeroinitializer, ptr %ca22.12.a1, align 8
  store %t22 %v158, ptr %ca22.12.a1, align 8
  %ca22.12.a1.v = load [2 x i64], ptr %ca22.12.a1, align 8
  %v169 = call i1 %v168(ptr %v153, [2 x i64] %ca22.12.a1.v, ptr %v159, ptr %v160)
  store i1 %v169, ptr %v154, align 1
  br label %bb24
bb23:
  store i1 false, ptr %v154, align 1
  br label %bb24
bb24:
  %v170 = load i1, ptr %v154, align 1
  %v171 = getelementptr inbounds [58 x i8], ptr @.g21, i64 0, i64 0
  %v172 = call i32 (ptr, ...) @printf(ptr %v171)
  %v174 = load ptr, ptr %v29, align 8
  %v176 = inttoptr i64 0 to ptr
  %v177 = icmp eq ptr %v174, %v176
  br i1 %v177, label %bb26, label %bb25
bb25:
  %v178 = getelementptr inbounds %t22, ptr @__tuzo_sel_setObject_forKey_, i32 0
  %v179 = load %t22, ptr %v178, align 8
  %v180 = load ptr, ptr %v110, align 8
  %v181 = getelementptr inbounds [12 x i8], ptr @.g22, i64 0, i64 0
  %v182 = getelementptr inbounds %t30, ptr %v174, i32 0, i32 0
  %v183 = load ptr, ptr %v182, align 1
  %v184 = getelementptr inbounds %t20, ptr %v183, i32 0, i32 3
  %v185 = load ptr, ptr %v184, align 1
  %v186 = bitcast ptr %v185 to ptr
  %v187 = getelementptr inbounds %t24, ptr %v186, i32 0, i32 275
  %v188 = load ptr, ptr %v187, align 1
  %v189 = bitcast ptr %v188 to ptr
  store [2 x i64] zeroinitializer, ptr %ca25.12.a1, align 8
  store %t22 %v179, ptr %ca25.12.a1, align 8
  %ca25.12.a1.v = load [2 x i64], ptr %ca25.12.a1, align 8
  %v190 = call i1 %v189(ptr %v174, [2 x i64] %ca25.12.a1.v, ptr %v180, ptr %v181)
  store i1 %v190, ptr %v175, align 1
  br label %bb27
bb26:
  store i1 false, ptr %v175, align 1
  br label %bb27
bb27:
  %v191 = load i1, ptr %v175, align 1
  store i1 %v191, ptr %v173, align 1
  %v192 = load i1, ptr %v173, align 1
  %v193 = icmp eq i1 %v192, false
  br i1 %v193, label %bb28, label %bb29
bb28:
  %v194 = getelementptr inbounds [65 x i8], ptr @.g23, i64 0, i64 0
  %v195 = call i32 (ptr, ...) @printf(ptr %v194)
  br label %bb30
bb29:
  br label %bb30
bb30:
  %v196 = getelementptr inbounds [41 x i8], ptr @.g24, i64 0, i64 0
  %v197 = call i32 (ptr, ...) @printf(ptr %v196)
  %v198 = load ptr, ptr %v29, align 8
  %v199 = inttoptr i64 0 to ptr
  %v200 = icmp eq ptr %v198, %v199
  br i1 %v200, label %bb32, label %bb31
bb31:
  %v201 = getelementptr inbounds %t22, ptr @__tuzo_sel_performSelectorTest_, i32 0
  %v202 = load %t22, ptr %v201, align 8
  %v203 = getelementptr inbounds [28 x i8], ptr @.g27, i64 0, i64 0
  %v204 = getelementptr inbounds %t30, ptr %v198, i32 0, i32 0
  %v205 = load ptr, ptr %v204, align 1
  %v206 = getelementptr inbounds %t20, ptr %v205, i32 0, i32 3
  %v207 = load ptr, ptr %v206, align 1
  %v208 = bitcast ptr %v207 to ptr
  %v209 = getelementptr inbounds %t24, ptr %v208, i32 0, i32 336
  %v210 = load ptr, ptr %v209, align 1
  %v211 = bitcast ptr %v210 to ptr
  store [2 x i64] zeroinitializer, ptr %ca31.11.a1, align 8
  store %t22 %v202, ptr %ca31.11.a1, align 8
  %ca31.11.a1.v = load [2 x i64], ptr %ca31.11.a1, align 8
  call void %v211(ptr %v198, [2 x i64] %ca31.11.a1.v, ptr %v203)
  br label %bb33
bb32:
  br label %bb33
bb33:
  %v212 = getelementptr inbounds [47 x i8], ptr @.g28, i64 0, i64 0
  %v213 = call i32 (ptr, ...) @printf(ptr %v212)
  %v214 = load ptr, ptr %v68, align 8
  %v215 = inttoptr i64 0 to ptr
  %v216 = icmp eq ptr %v214, %v215
  br i1 %v216, label %bb35, label %bb34
bb34:
  %v217 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v218 = load %t22, ptr %v217, align 8
  %v219 = getelementptr inbounds %t27, ptr %v214, i32 0, i32 0
  %v220 = load ptr, ptr %v219, align 1
  %v221 = getelementptr inbounds %t20, ptr %v220, i32 0, i32 3
  %v222 = load ptr, ptr %v221, align 1
  %v223 = bitcast ptr %v222 to ptr
  %v224 = getelementptr inbounds %t24, ptr %v223, i32 0, i32 231
  %v225 = load ptr, ptr %v224, align 1
  %v226 = bitcast ptr %v225 to ptr
  store [2 x i64] zeroinitializer, ptr %ca34.10.a1, align 8
  store %t22 %v218, ptr %ca34.10.a1, align 8
  %ca34.10.a1.v = load [2 x i64], ptr %ca34.10.a1, align 8
  call void %v226(ptr %v214, [2 x i64] %ca34.10.a1.v)
  br label %bb36
bb35:
  br label %bb36
bb36:
  %v227 = load ptr, ptr %v89, align 8
  %v228 = inttoptr i64 0 to ptr
  %v229 = icmp eq ptr %v227, %v228
  br i1 %v229, label %bb38, label %bb37
bb37:
  %v230 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v231 = load %t22, ptr %v230, align 8
  %v232 = getelementptr inbounds %t27, ptr %v227, i32 0, i32 0
  %v233 = load ptr, ptr %v232, align 1
  %v234 = getelementptr inbounds %t20, ptr %v233, i32 0, i32 3
  %v235 = load ptr, ptr %v234, align 1
  %v236 = bitcast ptr %v235 to ptr
  %v237 = getelementptr inbounds %t24, ptr %v236, i32 0, i32 231
  %v238 = load ptr, ptr %v237, align 1
  %v239 = bitcast ptr %v238 to ptr
  store [2 x i64] zeroinitializer, ptr %ca37.10.a1, align 8
  store %t22 %v231, ptr %ca37.10.a1, align 8
  %ca37.10.a1.v = load [2 x i64], ptr %ca37.10.a1, align 8
  call void %v239(ptr %v227, [2 x i64] %ca37.10.a1.v)
  br label %bb39
bb38:
  br label %bb39
bb39:
  %v240 = load ptr, ptr %v110, align 8
  %v241 = inttoptr i64 0 to ptr
  %v242 = icmp eq ptr %v240, %v241
  br i1 %v242, label %bb41, label %bb40
bb40:
  %v243 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v244 = load %t22, ptr %v243, align 8
  %v245 = getelementptr inbounds %t27, ptr %v240, i32 0, i32 0
  %v246 = load ptr, ptr %v245, align 1
  %v247 = getelementptr inbounds %t20, ptr %v246, i32 0, i32 3
  %v248 = load ptr, ptr %v247, align 1
  %v249 = bitcast ptr %v248 to ptr
  %v250 = getelementptr inbounds %t24, ptr %v249, i32 0, i32 231
  %v251 = load ptr, ptr %v250, align 1
  %v252 = bitcast ptr %v251 to ptr
  store [2 x i64] zeroinitializer, ptr %ca40.10.a1, align 8
  store %t22 %v244, ptr %ca40.10.a1, align 8
  %ca40.10.a1.v = load [2 x i64], ptr %ca40.10.a1, align 8
  call void %v252(ptr %v240, [2 x i64] %ca40.10.a1.v)
  br label %bb42
bb41:
  br label %bb42
bb42:
  %v253 = load ptr, ptr %v29, align 8
  %v254 = bitcast ptr %v253 to ptr
  %v255 = inttoptr i64 0 to ptr
  %v256 = icmp eq ptr %v254, %v255
  br i1 %v256, label %bb44, label %bb43
bb43:
  %v257 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v258 = load %t22, ptr %v257, align 8
  %v259 = getelementptr inbounds %t27, ptr %v254, i32 0, i32 0
  %v260 = load ptr, ptr %v259, align 1
  %v261 = getelementptr inbounds %t20, ptr %v260, i32 0, i32 3
  %v262 = load ptr, ptr %v261, align 1
  %v263 = bitcast ptr %v262 to ptr
  %v264 = getelementptr inbounds %t24, ptr %v263, i32 0, i32 231
  %v265 = load ptr, ptr %v264, align 1
  %v266 = bitcast ptr %v265 to ptr
  store [2 x i64] zeroinitializer, ptr %ca43.10.a1, align 8
  store %t22 %v258, ptr %ca43.10.a1, align 8
  %ca43.10.a1.v = load [2 x i64], ptr %ca43.10.a1, align 8
  call void %v266(ptr %v254, [2 x i64] %ca43.10.a1.v)
  br label %bb45
bb44:
  br label %bb45
bb45:
  %v267 = load ptr, ptr %v5, align 8
  %v268 = bitcast ptr %v267 to ptr
  %v269 = inttoptr i64 0 to ptr
  %v270 = icmp eq ptr %v268, %v269
  br i1 %v270, label %bb47, label %bb46
bb46:
  %v271 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v272 = load %t22, ptr %v271, align 8
  %v273 = getelementptr inbounds %t27, ptr %v268, i32 0, i32 0
  %v274 = load ptr, ptr %v273, align 1
  %v275 = getelementptr inbounds %t20, ptr %v274, i32 0, i32 3
  %v276 = load ptr, ptr %v275, align 1
  %v277 = bitcast ptr %v276 to ptr
  %v278 = getelementptr inbounds %t24, ptr %v277, i32 0, i32 231
  %v279 = load ptr, ptr %v278, align 1
  %v280 = bitcast ptr %v279 to ptr
  store [2 x i64] zeroinitializer, ptr %ca46.10.a1, align 8
  store %t22 %v272, ptr %ca46.10.a1, align 8
  %ca46.10.a1.v = load [2 x i64], ptr %ca46.10.a1, align 8
  call void %v280(ptr %v268, [2 x i64] %ca46.10.a1.v)
  br label %bb48
bb47:
  br label %bb48
bb48:
  %v281 = getelementptr inbounds [55 x i8], ptr @.g31, i64 0, i64 0
  %v282 = call i32 (ptr, ...) @printf(ptr %v281)
  call void @tuzo_autoreleasepool_pop(ptr %v2)
  %v283 = add i32 0, 0
  ret i32 %v283
}

declare i32 @tuzo_np_bigint_compare(ptr, ptr)
declare ptr @tuzo_np_bigint_multiply_small(ptr, i32)
declare ptr @tuzo_autoreleasepool_push()
declare void @tuzo_autoreleasepool_pop(ptr)
declare i32 @printf(ptr, ...)
declare ptr @"CL_NPObject$CM_alloc$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_init$A_0"(ptr, [2 x i64])
declare void @"CL_NPObject$IM_dealloc$A_0"(ptr, [2 x i64])
declare i32 @strcmp(ptr, ptr)
declare ptr @"CL_tuzo_root$IM_description$A_0"(ptr, [2 x i64])
declare i1 @"CL_tuzo_root$IM_isEqual$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOfClass$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOf$A_1"(ptr, [2 x i64], ptr)
declare void @"CL_NPObject$IM_release$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_retain$A_0"(ptr, [2 x i64])
