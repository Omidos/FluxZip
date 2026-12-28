import type { SVGProps } from "react";
import { android } from "../api";
import { materialIconPaths } from "./MaterialIconPaths";
import { Home, Archive, Folder, File, Upload, Download, Shield, Lock, Sun, Moon, Search, Check, X, ChevronDown, ChevronRight, Cpu, Zap, Minimize, Pencil, Trash2, ArrowLeft, Globe, Plus, MoreVertical, Menu, FileArchive, Package, FileText, FileImage, FileAudio, FileVideo, FileSpreadsheet, HardDrive, Grid2X2, List, ArrowDownUp, CheckSquare, Square, ChevronUp, Settings2, CheckCircle2, AlertCircle, Info, Smartphone, XCircle } from "lucide-react";

const icons = {home:Home,archive:Archive,folder:Folder,file:File,upload:Upload,download:Download,shield:Shield,lock:Lock,sun:Sun,moon:Moon,search:Search,check:Check,x:X,chevronDown:ChevronDown,chevronRight:ChevronRight,cpu:Cpu,zap:Zap,minimize:Minimize,edit:Pencil,trash:Trash2,arrowLeft:ArrowLeft,globe:Globe,plus:Plus,more:MoreVertical,menu:Menu,fileArchive:FileArchive,package:Package,fileText:FileText,fileImage:FileImage,fileAudio:FileAudio,fileVideo:FileVideo,fileSpreadsheet:FileSpreadsheet,drive:HardDrive,grid:Grid2X2,list:List,sort:ArrowDownUp,select:CheckSquare,square:Square,chevronUp:ChevronUp,settings:Settings2,checkCircle:CheckCircle2,alert:AlertCircle,info:Info,phone:Smartphone,cancelCircle:XCircle};
export type IconName = keyof typeof icons;
interface IconProps extends SVGProps<SVGSVGElement> {name:IconName;size?:number;}
export function Icon({name,size=18,...rest}:IconProps){
  if (android) return <svg width={size} height={size} viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true" focusable="false" {...rest}>{materialIconPaths[name].map((path,i)=><path key={i} d={path}/>)}</svg>;
  const Glyph=icons[name];return <Glyph size={size} strokeWidth={1.8} aria-hidden="true" {...rest}/>;
}
