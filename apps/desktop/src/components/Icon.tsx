import type { SVGProps } from "react";
import { Home, Archive, Folder, File, Upload, Download, Shield, Lock, Sun, Moon, Search, Check, X, ChevronDown, ChevronRight, Cpu, Zap, Minimize, Trash2, ArrowLeft, Globe, Plus } from "lucide-react";

const icons = {home:Home,archive:Archive,folder:Folder,file:File,upload:Upload,download:Download,shield:Shield,lock:Lock,sun:Sun,moon:Moon,search:Search,check:Check,x:X,chevronDown:ChevronDown,chevronRight:ChevronRight,cpu:Cpu,zap:Zap,minimize:Minimize,trash:Trash2,arrowLeft:ArrowLeft,globe:Globe,plus:Plus};
export type IconName = keyof typeof icons;
interface IconProps extends SVGProps<SVGSVGElement> {name:IconName;size?:number;}
export function Icon({name,size=18,...rest}:IconProps){
  const Glyph=icons[name];return <Glyph size={size} strokeWidth={1.8} aria-hidden="true" {...rest}/>;
}
